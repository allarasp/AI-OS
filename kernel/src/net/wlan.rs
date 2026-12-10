//! The Wi-Fi interface: its own smoltcp interface and DHCP lease over the
//! card's link (drivers/iwl.rs), separate from the Ethernet stack, so the
//! wired connection (and remote development over it) is never disturbed.

use crate::drivers::iwl::{self, Card};
use crate::sys::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{self, Device, DeviceCapabilities, Medium};
use smoltcp::socket::dhcpv4;
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpAddress, IpCidr, Ipv4Address, Ipv4Cidr};

pub struct WNet {
    iface: Interface,
    sockets: SocketSet<'static>,
    dhcp: SocketHandle,
    pub ip: Option<Ipv4Cidr>,
    pub gateway: Option<Ipv4Address>,
    pub dns: Vec<Ipv4Address>,
}

static WNET: IrqLock<Option<WNet>> = IrqLock::new(None);

fn now() -> Instant {
    Instant::from_millis(crate::time::uptime_ms() as i64)
}

struct Dev<'a>(&'a mut Card);
pub struct Rx(Vec<u8>);
pub struct Tx<'a>(&'a mut Card);

impl phy::RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}
impl<'a> phy::TxToken for Tx<'a> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut b = vec![0u8; len];
        let r = f(&mut b);
        self.0.link_send(&b);
        r
    }
}
impl<'d> Device for Dev<'d> {
    type RxToken<'a>
        = Rx
    where
        Self: 'a;
    type TxToken<'a>
        = Tx<'a>
    where
        Self: 'a;
    fn receive(&mut self, _t: Instant) -> Option<(Rx, Tx<'_>)> {
        if !self.0.link_can_send() {
            return None;
        }
        let f = self.0.link_recv()?;
        Some((Rx(f), Tx(self.0)))
    }
    fn transmit(&mut self, _t: Instant) -> Option<Tx<'_>> {
        self.0.link_can_send().then(|| Tx(self.0))
    }
    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ethernet;
        c.max_transmission_unit = 1514;
        c.max_burst_size = Some(16);
        c
    }
}

/// Start the interface on a fresh link (DHCP from scratch).
pub fn start(mac: [u8; 6]) {
    let mut cfg = Config::new(HardwareAddress::Ethernet(EthernetAddress(mac)));
    cfg.random_seed = crate::sys::rng::u64();
    let iface = iwl::with_link(|c| Interface::new(cfg, &mut Dev(c), now()));
    let Some(iface) = iface else { return };
    let mut sockets = SocketSet::new(vec![]);
    let dhcp = sockets.add(dhcpv4::Socket::new());
    *WNET.lock() = Some(WNet { iface, sockets, dhcp, ip: None, gateway: None, dns: Vec::new() });
}

pub fn stop() {
    *WNET.lock() = None;
}

/// From the main loop: frames through the card, the interface, DHCP.
pub fn poll() {
    let mut g = WNET.lock();
    if super::WIFI_UPLINK.load(core::sync::atomic::Ordering::Relaxed) {
        // the main stack runs over the link
        *g = None;
        return;
    }
    if g.is_none() {
        // a link without this interface (e.g. back on Ethernet): start it
        if let Some(mac) = iwl::link_mac() {
            drop(g);
            start(mac);
            g = WNET.lock();
        }
    }
    let Some(w) = g.as_mut() else { return };
    let alive = iwl::with_link(|c| {
        c.poll_link();
        if !c.linked() {
            return false;
        }
        w.iface.poll(now(), &mut Dev(c), &mut w.sockets);
        true
    });
    match alive {
        Some(true) => {}
        // the card is busy (a Wi-Fi command runs): next time
        None if iwl::busy() => return,
        _ => {
            *g = None;
            crate::warn!("wifi: interface stopped (the link ended)");
            return;
        }
    }
    match w.sockets.get_mut::<dhcpv4::Socket>(w.dhcp).poll() {
        Some(dhcpv4::Event::Configured(c)) => {
            w.iface.update_ip_addrs(|a| {
                a.clear();
                let _ = a.push(IpCidr::Ipv4(c.address));
            });
            if let Some(r) = c.router {
                let _ = w.iface.routes_mut().add_default_ipv4_route(r);
            }
            w.ip = Some(c.address);
            w.gateway = c.router;
            w.dns = c.dns_servers.iter().cloned().collect();
            crate::info!("wifi: DHCP {} gw {:?}", c.address, c.router);
        }
        Some(dhcpv4::Event::Deconfigured) => {
            w.iface.update_ip_addrs(|a| a.clear());
            w.iface.routes_mut().remove_default_ipv4_route();
            w.ip = None;
            w.gateway = None;
        }
        None => {}
    }
}

pub fn describe() -> Vec<String> {
    let g = WNET.lock();
    let Some(w) = g.as_ref() else { return Vec::new() };
    vec![
        format!("address   {}", w.ip.map(|i| format!("{}", i)).unwrap_or("(DHCP pending)".into())),
        format!("gateway   {}", w.gateway.map(|i| format!("{}", i)).unwrap_or("-".into())),
        format!("dns       {}", w.dns.iter().map(|d| format!("{}", d)).collect::<Vec<_>>().join(", ")),
    ]
}

pub fn gateway() -> Option<Ipv4Address> {
    WNET.lock().as_ref().and_then(|w| w.gateway)
}

/// ICMP echo over Wi-Fi.
pub async fn ping(ip: Ipv4Address, count: u16) -> Vec<String> {
    use smoltcp::phy::ChecksumCapabilities;
    use smoltcp::socket::icmp;
    use smoltcp::wire::{Icmpv4Packet, Icmpv4Repr};
    let ident = (crate::sys::rng::u64() & 0xffff) as u16;
    let h = {
        let mut g = WNET.lock();
        let Some(w) = g.as_mut() else { return vec!["Wi-Fi is not connected".into()] };
        let mut s = icmp::Socket::new(
            icmp::PacketBuffer::new(vec![icmp::PacketMetadata::EMPTY; 8], vec![0u8; 2048]),
            icmp::PacketBuffer::new(vec![icmp::PacketMetadata::EMPTY; 8], vec![0u8; 2048]),
        );
        if s.bind(icmp::Endpoint::Ident(ident)).is_err() {
            return vec!["could not open an ICMP socket".into()];
        }
        w.sockets.add(s)
    };
    let mut out = Vec::new();
    let mut got = 0;
    for seq in 0..count {
        let data = [0x41u8; 32];
        let repr = Icmpv4Repr::EchoRequest { ident, seq_no: seq, data: &data };
        let t0 = crate::time::uptime_ms();
        {
            let mut g = WNET.lock();
            let Some(w) = g.as_mut() else { break };
            let s = w.sockets.get_mut::<icmp::Socket>(h);
            if let Ok(buf) = s.send(repr.buffer_len(), IpAddress::Ipv4(ip)) {
                repr.emit(&mut Icmpv4Packet::new_unchecked(buf), &ChecksumCapabilities::default());
            }
        }
        let reply = core::future::poll_fn(|_| {
            let mut g = WNET.lock();
            let Some(w) = g.as_mut() else { return core::task::Poll::Ready(false) };
            let s = w.sockets.get_mut::<icmp::Socket>(h);
            while s.can_recv() {
                if let Ok((buf, _)) = s.recv() {
                    if let Ok(p) = Icmpv4Packet::new_checked(buf) {
                        if let Ok(Icmpv4Repr::EchoReply { seq_no, .. }) = Icmpv4Repr::parse(&p, &ChecksumCapabilities::ignored()) {
                            if seq_no == seq {
                                return core::task::Poll::Ready(true);
                            }
                        }
                    }
                }
            }
            if crate::time::uptime_ms() > t0 + 2000 {
                core::task::Poll::Ready(false)
            } else {
                core::task::Poll::Pending
            }
        })
        .await;
        let ms = crate::time::uptime_ms() - t0;
        if reply {
            got += 1;
            out.push(format!("reply from {} over Wi-Fi: seq {} time {} ms", ip, seq, ms));
            let next = t0 + 1000;
            while crate::time::uptime_ms() < next {
                crate::sys::task::yield_now().await;
            }
        } else {
            out.push(format!("no reply from {} (seq {})", ip, seq));
        }
    }
    if let Some(w) = WNET.lock().as_mut() {
        w.sockets.remove(h);
    }
    out.push(format!("{} of {} replies", got, count));
    out
}

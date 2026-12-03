//! Networking: NIC driver → smoltcp (IPv4, DHCP, DNS, TCP) → async streams.
//!
//! Everything is polled from the main loop. Network futures (TLS sessions,
//! HTTP requests to the AI) are ordinary `async fn`s driven by the kernel's
//! task executor; they return `Pending` until the socket has data.

pub mod devd;
pub mod e1000e;
pub mod https;
pub mod pair;
pub mod tcp;

use crate::sys::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{self, Device, DeviceCapabilities, Medium};
use smoltcp::socket::{dhcpv4, dns, tcp as stcp};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpAddress, IpCidr, Ipv4Address, Ipv4Cidr};

pub struct Net {
    pub nic: e1000e::E1000,
    pub iface: Interface,
    pub sockets: SocketSet<'static>,
    dhcp: SocketHandle,
    pub dns: Option<SocketHandle>,
    pub ip: Option<Ipv4Cidr>,
    pub gateway: Option<Ipv4Address>,
    pub dns_servers: Vec<Ipv4Address>,
    pub pci: (u8, u8, u8),
    next_port: u16,
    pub graveyard: Vec<(SocketHandle, u64)>,
}

pub static NET: IrqLock<Option<Net>> = IrqLock::new(None);
static UP: AtomicBool = AtomicBool::new(false);

fn now() -> Instant {
    Instant::from_millis(crate::time::uptime_ms() as i64)
}

struct Dev<'a>(&'a mut e1000e::E1000);
pub struct Rx(Vec<u8>);
pub struct Tx<'a>(&'a mut e1000e::E1000);

impl phy::RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}
impl<'a> phy::TxToken for Tx<'a> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        self.0.send_with(len, f)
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
        if !self.0.can_send() {
            return None;
        }
        let f = self.0.recv()?;
        Some((Rx(f), Tx(self.0)))
    }
    fn transmit(&mut self, _t: Instant) -> Option<Tx<'_>> {
        if self.0.can_send() {
            Some(Tx(self.0))
        } else {
            None
        }
    }
    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ethernet;
        c.max_transmission_unit = 1514;
        c.max_burst_size = Some(32);
        c
    }
}

pub fn init() {
    let m = crate::hw::machine();
    let Some(d) = m.pci.iter().find(|d| e1000e::supported(d).is_some()) else {
        crate::info!("net: no supported network controller");
        return;
    };
    let Some(mut nic) = e1000e::E1000::new(d) else {
        crate::warn!("net: {:04x}:{:04x} init failed", d.vendor, d.device);
        return;
    };
    let mac = EthernetAddress(nic.mac);
    crate::info!("net: {} {} link {}", nic.model, mac, if nic.link_up() { "up" } else { "down" });
    let mut cfg = Config::new(HardwareAddress::Ethernet(mac));
    cfg.random_seed = crate::sys::rng::u64();
    let iface = Interface::new(cfg, &mut Dev(&mut nic), now());
    let mut sockets = SocketSet::new(vec![]);
    let dhcp = sockets.add(dhcpv4::Socket::new());
    *NET.lock() = Some(Net {
        nic,
        iface,
        sockets,
        dhcp,
        dns: None,
        ip: None,
        gateway: None,
        dns_servers: Vec::new(),
        pci: (d.bus, d.dev, d.func),
        next_port: 49152 + (crate::sys::rng::u64() % 8192) as u16,
        graveyard: Vec::new(),
    });
}

pub fn quiesce() {
    if let Some(n) = NET.lock().as_ref() {
        n.nic.stop();
    }
}

pub fn owns(d: &crate::hw::pci::Device) -> bool {
    NET.lock().as_ref().map(|n| n.pci == (d.bus, d.dev, d.func)).unwrap_or(false)
}

pub fn present() -> bool {
    NET.lock().is_some()
}

pub fn is_up() -> bool {
    UP.load(Ordering::Relaxed)
}

pub fn status() -> String {
    status_inner()
}

fn status_inner() -> String {
    match NET.lock().as_ref() {
        None => String::from("no supported network adapter"),
        Some(n) if !n.nic.link_up() => format!("{}: cable unplugged / no link", n.nic.model),
        Some(n) => match n.ip {
            Some(ip) => format!("{} {} Mbit/s, {} via {}", n.nic.model, n.nic.speed_mbps(), ip, n.gateway.map(|g| format!("{}", g)).unwrap_or("-".into())),
            None => format!("{} link up, waiting for DHCP (sent {}, received {} packets)", n.nic.model, n.nic.tx_packets, n.nic.rx_packets),
        },
    }
}

pub fn describe() -> Vec<String> {
    let g = NET.lock();
    let Some(n) = g.as_ref() else {
        return vec![String::from("no supported network adapter found")];
    };
    vec![
        format!("adapter   {}  MAC {}", n.nic.model, EthernetAddress(n.nic.mac)),
        format!("link      {}", if n.nic.link_up() { format!("up, {} Mbit/s", n.nic.speed_mbps()) } else { String::from("down") }),
        format!("address   {}", n.ip.map(|i| format!("{}", i)).unwrap_or("(DHCP pending)".into())),
        format!("gateway   {}", n.gateway.map(|i| format!("{}", i)).unwrap_or("-".into())),
        format!("dns       {}", n.dns_servers.iter().map(|d| format!("{}", d)).collect::<Vec<_>>().join(", ")),
        format!("traffic   rx {} pkts / {} KB, tx {} pkts / {} KB", n.nic.rx_packets, n.nic.rx_bytes / 1024, n.nic.tx_packets, n.nic.tx_bytes / 1024),
        format!("errors    rx {}{}", n.nic.rx_errors, if n.nic.promisc { "  (promiscuous fallback on)" } else { "" }),
        format!("regs      {}", n.nic.regs()),
        format!("mgmt      {}", if n.nic.pch { if n.nic.me_present() { "PCH LAN, Intel ME firmware present" } else { "PCH LAN" } } else { "discrete MAC" }),
    ]
}

/// Drive the stack: move packets, run DHCP, update configuration.
pub fn poll() {
    let mut g = NET.lock();
    let Some(n) = g.as_mut() else { return };
    let t = now();
    n.iface.poll(t, &mut Dev(&mut n.nic), &mut n.sockets);
    let ms = crate::time::uptime_ms();
    let mut i = 0;
    while i < n.graveyard.len() {
        let (h, deadline) = n.graveyard[i];
        let st = n.sockets.get::<stcp::Socket>(h).state();
        if st == stcp::State::Closed || st == stcp::State::TimeWait || ms > deadline {
            n.sockets.remove(h);
            n.graveyard.swap_remove(i);
        } else {
            i += 1;
        }
    }
    // No lease after 15 s with the link up: open the receive filter in case
    // the firmware left it in a state that drops our unicast DHCP offers.
    if n.ip.is_none() && !n.nic.promisc && ms > 15_000 && n.nic.link_up() {
        n.nic.set_promisc(true);
        crate::warn!("net: no DHCP lease after 15 s (rx {} tx {} pkts); receive filter opened", n.nic.rx_packets, n.nic.tx_packets);
        crate::info!("net: {}", n.nic.regs());
    }
    let ev = match n.sockets.get_mut::<dhcpv4::Socket>(n.dhcp).poll() {
        Some(dhcpv4::Event::Configured(c)) => Some(Some((c.address, c.router, c.dns_servers.iter().cloned().collect::<Vec<_>>()))),
        Some(dhcpv4::Event::Deconfigured) => Some(None),
        None => None,
    };
    struct Cfg {
        address: Ipv4Cidr,
        router: Option<Ipv4Address>,
        dns_servers: Vec<Ipv4Address>,
    }
    let ev = ev.map(|o| o.map(|(address, router, dns_servers)| Cfg { address, router, dns_servers }));
    match ev {
        Some(Some(c)) => {
            n.iface.update_ip_addrs(|a| {
                a.clear();
                let _ = a.push(IpCidr::Ipv4(c.address));
            });
            if let Some(r) = c.router {
                let _ = n.iface.routes_mut().add_default_ipv4_route(r);
            }
            n.ip = Some(c.address);
            n.gateway = c.router;
            n.dns_servers = c.dns_servers.iter().cloned().collect();
            if n.dns_servers.is_empty() {
                n.dns_servers.push(Ipv4Address::new(1, 1, 1, 1));
            }
            let servers: Vec<IpAddress> = n.dns_servers.iter().map(|&a| IpAddress::Ipv4(a)).collect();
            if let Some(h) = n.dns.take() {
                n.sockets.remove(h);
            }
            n.dns = Some(n.sockets.add(dns::Socket::new(&servers, vec![])));
            UP.store(true, Ordering::Relaxed);
            crate::info!("net: DHCP {} gw {:?} dns {:?}", c.address, c.router, n.dns_servers);
        }
        Some(None) if n.ip.is_none() => {} // initial reset, nothing to undo
        Some(None) => {
            n.iface.update_ip_addrs(|a| a.clear());
            n.iface.routes_mut().remove_default_ipv4_route();
            n.ip = None;
            UP.store(false, Ordering::Relaxed);
            crate::warn!("net: DHCP lease lost");
        }
        None => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetError {
    NoNetwork,
    DnsFailed,
    ConnectFailed,
    Closed,
    Timeout,
}

impl core::fmt::Display for NetError {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str(match self {
            NetError::NoNetwork => "network is not up",
            NetError::DnsFailed => "DNS lookup failed",
            NetError::ConnectFailed => "connection refused or unreachable",
            NetError::Closed => "connection closed",
            NetError::Timeout => "timed out",
        })
    }
}

/// Resolve a host name to an IPv4 address.
pub async fn resolve(name: &str) -> Result<Ipv4Address, NetError> {
    if let Ok(ip) = name.parse::<Ipv4Address>() {
        return Ok(ip);
    }
    let q = {
        let mut g = NET.lock();
        let n = g.as_mut().ok_or(NetError::NoNetwork)?;
        let h = n.dns.ok_or(NetError::NoNetwork)?;
        let cx = n.iface.context();
        n.sockets.get_mut::<dns::Socket>(h).start_query(cx, name, smoltcp::wire::DnsQueryType::A).map_err(|_| NetError::DnsFailed)?
    };
    let deadline = crate::time::uptime_ms() + 8000;
    core::future::poll_fn(|_| {
        let mut g = NET.lock();
        let Some(n) = g.as_mut() else { return core::task::Poll::Ready(Err(NetError::NoNetwork)) };
        let Some(h) = n.dns else { return core::task::Poll::Ready(Err(NetError::NoNetwork)) };
        match n.sockets.get_mut::<dns::Socket>(h).get_query_result(q) {
            Ok(addrs) => core::task::Poll::Ready(
                addrs
                    .iter()
                    .find_map(|a| match a {
                        IpAddress::Ipv4(v) => Some(*v),
                        #[allow(unreachable_patterns)]
                        _ => None,
                    })
                    .ok_or(NetError::DnsFailed),
            ),
            Err(dns::GetQueryResultError::Pending) => {
                if crate::time::uptime_ms() > deadline {
                    core::task::Poll::Ready(Err(NetError::Timeout))
                } else {
                    core::task::Poll::Pending
                }
            }
            Err(_) => core::task::Poll::Ready(Err(NetError::DnsFailed)),
        }
    })
    .await
}

/// Open a TCP connection.
pub async fn connect(ip: Ipv4Address, port: u16) -> Result<tcp::TcpStream, NetError> {
    let h = {
        let mut g = NET.lock();
        let n = g.as_mut().ok_or(NetError::NoNetwork)?;
        let rx = stcp::SocketBuffer::new(vec![0u8; 64 * 1024]);
        let tx = stcp::SocketBuffer::new(vec![0u8; 32 * 1024]);
        let mut s = stcp::Socket::new(rx, tx);
        s.set_nagle_enabled(false);
        s.set_timeout(Some(smoltcp::time::Duration::from_secs(60)));
        s.set_keep_alive(Some(smoltcp::time::Duration::from_secs(20)));
        let h = n.sockets.add(s);
        n.next_port = if n.next_port >= 65000 { 49152 } else { n.next_port + 1 };
        let lp = n.next_port;
        let cx = n.iface.context();
        if n.sockets.get_mut::<stcp::Socket>(h).connect(cx, (IpAddress::Ipv4(ip), port), lp).is_err() {
            n.sockets.remove(h);
            return Err(NetError::ConnectFailed);
        }
        h
    };
    let deadline = crate::time::uptime_ms() + 10_000;
    let r = core::future::poll_fn(|_| {
        let mut g = NET.lock();
        let Some(n) = g.as_mut() else { return core::task::Poll::Ready(Err(NetError::NoNetwork)) };
        let s = n.sockets.get_mut::<stcp::Socket>(h);
        if s.may_send() {
            core::task::Poll::Ready(Ok(()))
        } else if !s.is_open() {
            core::task::Poll::Ready(Err(NetError::ConnectFailed))
        } else if crate::time::uptime_ms() > deadline {
            core::task::Poll::Ready(Err(NetError::Timeout))
        } else {
            core::task::Poll::Pending
        }
    })
    .await;
    match r {
        Ok(()) => Ok(tcp::TcpStream { h, closed: false }),
        Err(e) => {
            if let Some(n) = NET.lock().as_mut() {
                n.sockets.remove(h);
            }
            Err(e)
        }
    }
}

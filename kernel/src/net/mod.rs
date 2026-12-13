//! Networking: NIC driver → smoltcp (IPv4, DHCP, DNS, TCP) → async streams.
//!
//! Everything is polled from the main loop. Network futures (TLS sessions,
//! HTTP requests to the AI) are ordinary `async fn`s driven by the kernel's
//! task executor; they return `Pending` until the socket has data.

pub mod cookies;
pub mod devd;
pub mod e1000e;
pub mod https;
pub mod tcp;
pub mod web;
pub mod wlan;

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
    dhcp: Option<SocketHandle>,
    pub dns: Option<SocketHandle>,
    pub ip: Option<Ipv4Cidr>,
    pub gateway: Option<Ipv4Address>,
    pub dns_servers: Vec<Ipv4Address>,
    pub pci: (u8, u8, u8),
    next_port: u16,
    pub graveyard: Vec<(SocketHandle, u64)>,
    dhcp_bound: bool,
    /// the static configuration (net_ip, net_gw, net_dns), for Ethernet
    fixed: Option<(Ipv4Cidr, Option<Ipv4Address>, Vec<Ipv4Address>)>,
    /// the stack runs over the Wi-Fi link (Ethernet has no link)
    pub on_wifi: bool,
    /// when the stack last started on Ethernet (for the DHCP fallback)
    eth_since: u64,
}

pub static NET: IrqLock<Option<Net>> = IrqLock::new(None);
static UP: AtomicBool = AtomicBool::new(false);
/// the main stack uses the Wi-Fi link (net/wlan.rs stands aside)
pub static WIFI_UPLINK: AtomicBool = AtomicBool::new(false);
/// `wifi uplink test N`: use Wi-Fi even with an Ethernet link, until then
static FORCE_WIFI_UNTIL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub fn force_wifi_for(ms: u64) {
    FORCE_WIFI_UNTIL.store(crate::time::uptime_ms() + ms, Ordering::Relaxed);
}

fn now() -> Instant {
    Instant::from_millis(crate::time::uptime_ms() as i64)
}

enum Dev<'a> {
    Eth(&'a mut e1000e::E1000),
    Wifi(&'a mut crate::drivers::iwl::Card),
}
pub struct Rx(Vec<u8>);
pub enum Tx<'a> {
    Eth(&'a mut e1000e::E1000),
    Wifi(&'a mut crate::drivers::iwl::Card),
}

impl phy::RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}
impl<'a> phy::TxToken for Tx<'a> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        match self {
            Tx::Eth(n) => n.send_with(len, f),
            Tx::Wifi(c) => {
                let mut b = vec![0u8; len];
                let r = f(&mut b);
                c.link_send(&b);
                r
            }
        }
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
        match self {
            Dev::Eth(n) => {
                if !n.can_send() {
                    return None;
                }
                let f = n.recv()?;
                Some((Rx(f), Tx::Eth(n)))
            }
            Dev::Wifi(c) => {
                if !c.link_can_send() {
                    return None;
                }
                let f = c.link_recv()?;
                Some((Rx(f), Tx::Wifi(c)))
            }
        }
    }
    fn transmit(&mut self, _t: Instant) -> Option<Tx<'_>> {
        match self {
            Dev::Eth(n) => n.can_send().then(|| Tx::Eth(n)),
            Dev::Wifi(c) => c.link_can_send().then(|| Tx::Wifi(c)),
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
    // after a hot deploy the previous AI-OS kernel left the NIC quiesced:
    // no reset needed (a reset drops the link for seconds)
    let warm = crate::boot_info().0 > 0;
    let Some(mut nic) = e1000e::E1000::new(d, warm) else {
        crate::warn!("net: {:04x}:{:04x} init failed", d.vendor, d.device);
        return;
    };
    let mac = EthernetAddress(nic.mac);
    crate::info!("net: {} {} link {}", nic.model, mac, if nic.link_up() { "up" } else { "down" });
    let mut cfg = Config::new(HardwareAddress::Ethernet(mac));
    cfg.random_seed = crate::sys::rng::u64();
    let iface = Interface::new(cfg, &mut Dev::Eth(&mut nic), now());
    let mut sockets = SocketSet::new(vec![]);
    // static configuration (set net_ip=192.168.1.50/24, net_gw=, net_dns=)
    // skips DHCP entirely
    let fixed = crate::sys::config::get("net_ip").and_then(|v| v.parse::<Ipv4Cidr>().ok());
    let dhcp = if fixed.is_some() { None } else { Some(sockets.add(dhcpv4::Socket::new())) };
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
        dhcp_bound: false,
        fixed: None,
        on_wifi: false,
        eth_since: 0,
    });
    // hot deploy: start with the previous kernel's lease (DHCP renews it)
    if fixed.is_none() {
        if let Some(l) = crate::sys::config::get("net_lease") {
            let mut it = l.split(',');
            if let Some(addr) = it.next().and_then(|v| v.parse::<Ipv4Cidr>().ok()) {
                let gw = it.next().and_then(|v| v.parse::<Ipv4Address>().ok());
                let dns: Vec<Ipv4Address> = it.filter_map(|v| v.parse().ok()).collect();
                let mut g = NET.lock();
                apply(g.as_mut().unwrap(), addr, gw, dns);
                crate::info!("net: kept lease {} from the previous kernel", addr);
            }
        }
    }
    if let Some(addr) = fixed {
        let gw = crate::sys::config::get("net_gw").and_then(|v| v.parse::<Ipv4Address>().ok());
        let dns: Vec<Ipv4Address> = crate::sys::config::get("net_dns").map(|v| v.split(',').filter_map(|d| d.trim().parse().ok()).collect()).unwrap_or_default();
        let mut g = NET.lock();
        let n = g.as_mut().unwrap();
        n.fixed = Some((addr, gw, dns.clone()));
        apply(n, addr, gw, dns);
        crate::info!("net: static address {} gw {:?}", addr, gw);
    }
}

/// Move the stack between Ethernet and the Wi-Fi link: the interface takes
/// that adapter's MAC address and gets a new lease (or the static one back).
fn switch_uplink(n: &mut Net, to_wifi: bool, wifi_mac: Option<[u8; 6]>) {
    n.iface.update_ip_addrs(|a| a.clear());
    n.iface.routes_mut().remove_default_ipv4_route();
    n.ip = None;
    n.gateway = None;
    n.dhcp_bound = false;
    UP.store(false, Ordering::Relaxed);
    let mac = if to_wifi { wifi_mac.unwrap_or(n.nic.mac) } else { n.nic.mac };
    n.iface.set_hardware_addr(HardwareAddress::Ethernet(EthernetAddress(mac)));
    n.on_wifi = to_wifi;
    WIFI_UPLINK.store(to_wifi, Ordering::Relaxed);
    if to_wifi {
        let h = match n.dhcp {
            Some(h) => h,
            None => {
                let h = n.sockets.add(dhcpv4::Socket::new());
                n.dhcp = Some(h);
                h
            }
        };
        n.sockets.get_mut::<dhcpv4::Socket>(h).reset();
        crate::info!("net: the network now runs over Wi-Fi");
    } else {
        match n.fixed.clone() {
            Some((addr, gw, dns)) => {
                if let Some(h) = n.dhcp.take() {
                    n.sockets.remove(h);
                }
                apply(n, addr, gw, dns);
            }
            None => {
                if let Some(h) = n.dhcp {
                    n.sockets.get_mut::<dhcpv4::Socket>(h).reset();
                }
            }
        }
        n.eth_since = crate::time::uptime_ms();
        crate::info!("net: back on Ethernet");
    }
}

fn apply(n: &mut Net, address: Ipv4Cidr, router: Option<Ipv4Address>, dns_servers: Vec<Ipv4Address>) {
    n.iface.update_ip_addrs(|a| {
        a.clear();
        let _ = a.push(IpCidr::Ipv4(address));
    });
    if let Some(r) = router {
        let _ = n.iface.routes_mut().add_default_ipv4_route(r);
    }
    n.ip = Some(address);
    n.gateway = router;
    let mut dns_servers = dns_servers;
    if dns_servers.is_empty() {
        dns_servers.push(Ipv4Address::new(1, 1, 1, 1));
    }
    if n.dns.is_some() && dns_servers == n.dns_servers {
        // same servers: keep the socket (and any query in flight)
        UP.store(true, Ordering::Relaxed);
        return;
    }
    n.dns_servers = dns_servers;
    let servers: Vec<IpAddress> = n.dns_servers.iter().map(|&a| IpAddress::Ipv4(a)).collect();
    if let Some(h) = n.dns.take() {
        n.sockets.remove(h);
    }
    n.dns = Some(n.sockets.add(dns::Socket::new(&servers, vec![])));
    UP.store(true, Ordering::Relaxed);
}

/// Physical-layer view: what we and the link partner advertise.
pub fn phy_report() -> Vec<String> {
    let g = NET.lock();
    let Some(n) = g.as_ref() else { return vec!["no adapter".into()] };
    let r = |x| n.nic.phy_read(x).map(|v| format!("{:04x}", v)).unwrap_or("----".into());
    let mut v = vec![
        format!("BMCR {} BMSR {} ID {}:{}", r(0), r(1), r(2), r(3)),
        format!("ANAR {} (we advertise)  ANLPAR {} (partner)", r(4), r(5)),
        format!("1000T-CTRL {} (we advertise gigabit: bits 8/9)  1000T-STAT {} (partner gigabit: bits 10/11)", r(9), r(10)),
        format!("MAC PHY_CTRL {:08x} (bit 3/6 = gigabit disabled, 1/2 = low-power link)", n.nic.phy_ctrl()),
    ];
    if let (Some(c), Some(st)) = (n.nic.phy_read(9), n.nic.phy_read(10)) {
        v.push(format!(
            "verdict: we {} gigabit, partner {} gigabit",
            if c & 0x300 != 0 { "offer" } else { "do NOT offer" },
            if st & 0xc00 != 0 { "offers" } else { "does not offer (cable/switch, or 100M port)" }
        ));
    }
    v
}

pub fn quiesce() {
    if let Some(n) = NET.lock().as_ref() {
        n.nic.stop();
    }
}

pub fn owns(d: &crate::hw::pci::Device) -> bool {
    NET.lock().as_ref().map(|n| n.pci == (d.bus, d.dev, d.func)).unwrap_or(false)
}

/// "ip/prefix,gw,dns1,dns2" for handing to the next kernel.
pub fn lease_string() -> Option<String> {
    let g = NET.lock();
    let n = g.as_ref()?;
    if n.on_wifi {
        return None; // the next kernel starts on Ethernet
    }
    let ip = n.ip?;
    let mut s = format!("{},{}", ip, n.gateway.map(|g| format!("{}", g)).unwrap_or_default());
    for d in &n.dns_servers {
        s.push_str(&format!(",{}", d));
    }
    Some(s)
}

/// (address, prefix length, gateway, first DNS server, link description)
pub fn summary() -> (Option<String>, u8, Option<String>, Option<String>, String) {
    match NET.lock().as_ref() {
        None => (None, 0, None, None, String::from("no network adapter")),
        Some(n) => (
            n.ip.map(|c| format!("{}", c.address())),
            n.ip.map(|c| c.prefix_len()).unwrap_or(0),
            n.gateway.map(|g| format!("{}", g)),
            n.dns_servers.first().map(|d| format!("{}", d)),
            if n.on_wifi { String::from("Wi-Fi") } else { format!("Ethernet {} Mbit/s", n.nic.speed_mbps()) },
        ),
    }
}

pub fn gateway() -> Option<String> {
    NET.lock().as_ref().and_then(|n| n.gateway).map(|g| format!("{}", g))
}

pub fn present() -> bool {
    NET.lock().is_some()
}

pub fn ethernet_link() -> bool {
    NET.lock().as_ref().map(|n| n.nic.link_up()).unwrap_or(false)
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
        Some(n) if n.on_wifi => match n.ip {
            Some(ip) => format!("Wi-Fi, {} via {}", ip, n.gateway.map(|g| format!("{}", g)).unwrap_or("-".into())),
            None => String::from("Wi-Fi, waiting for DHCP"),
        },
        Some(n) if !n.nic.link_up() => format!("{}: cable unplugged / no link", n.nic.model),
        Some(n) => match n.ip {
            Some(ip) => format!("{} {} Mbit/s, {} via {}", n.nic.model, n.nic.speed_mbps(), ip, n.gateway.map(|g| format!("{}", g)).unwrap_or("-".into())),
            None => format!("{} link up, waiting for DHCP (sent {}, hardware completed {}, received {})", n.nic.model, n.nic.tx_packets, n.nic.tx_done, n.nic.rx_packets),
        },
    }
}

pub fn describe() -> Vec<String> {
    if let Some(n) = NET.lock().as_mut() {
        n.nic.missed();
    }
    let g = NET.lock();
    let Some(n) = g.as_ref() else {
        return vec![String::from("no supported network adapter found")];
    };
    let v: Vec<String> = vec![
        format!("uplink    {}", if n.on_wifi { "Wi-Fi" } else { "Ethernet" }),
        format!("adapter   {}  MAC {}", n.nic.model, EthernetAddress(n.nic.mac)),
        format!("link      {}", if n.nic.link_up() { format!("up, {} Mbit/s", n.nic.speed_mbps()) } else { String::from("down") }),
        format!("address   {}", n.ip.map(|i| format!("{}", i)).unwrap_or("(DHCP pending)".into())),
        format!("gateway   {}", n.gateway.map(|i| format!("{}", i)).unwrap_or("-".into())),
        format!("dns       {}", n.dns_servers.iter().map(|d| format!("{}", d)).collect::<Vec<_>>().join(", ")),
        format!("traffic   rx {} pkts / {} KB, tx {} pkts / {} KB", n.nic.rx_packets, n.nic.rx_bytes / 1024, n.nic.tx_packets, n.nic.tx_bytes / 1024),
        format!("transmit  hardware completed {} of {} frames{}", n.nic.tx_done, n.nic.tx_packets, if n.nic.tx_recoveries > 0 { format!(", {} restarts", n.nic.tx_recoveries) } else { String::new() }),
        format!("errors    rx {}, missed (ring full) {}{}", n.nic.rx_errors, n.nic.rx_missed, if n.nic.promisc { "  (promiscuous fallback on)" } else { "" }),
        format!("diagnosis {}", diagnose(n)),
        {
            let r = n.nic.regs();
            let (a, b) = r.split_at(r.find("RXDCTL").unwrap_or(r.len()));
            format!("regs      {}\n          {}", a.trim(), b.trim())
        },
        format!("fixes     {}", if n.nic.notes.is_empty() { String::from("none needed") } else { n.nic.notes.join("; ") }),
        format!("mgmt      {}", if n.nic.pch { if n.nic.me_present() { "PCH LAN, Intel ME firmware present" } else { "PCH LAN" } } else { "discrete MAC" }),
    ];
    v.iter().flat_map(|l| l.split('\n').map(String::from).collect::<Vec<_>>()).collect()
}

fn diagnose(n: &Net) -> String {
    if !n.nic.link_up() {
        return "no link: check the cable and the switch/router port".into();
    }
    if n.ip.is_some() {
        return "working".into();
    }
    match (n.nic.tx_packets, n.nic.tx_done, n.nic.rx_packets) {
        (0, _, _) => "nothing sent yet".into(),
        (t, 0, _) if t > 0 => "transmit path stuck: the card accepts frames but never sends them".into(),
        (_, _, 0) => "frames go out but nothing comes back: receive path".into(),
        _ => "frames flow both ways but no DHCP answer: is there a DHCP server? try 'set net_ip=192.168.x.y/24' and 'set net_gw=192.168.x.1', then reboot".into(),
    }
}

/// Drive the stack: move packets, run DHCP, update configuration.
pub fn poll() {
    wlan::poll();
    let mut g = NET.lock();
    let Some(n) = g.as_mut() else { return };
    let t = now();
    // the uplink: Ethernet while it has a link, else the Wi-Fi link
    let ms0 = crate::time::uptime_ms();
    let forced = ms0 < FORCE_WIFI_UNTIL.load(Ordering::Relaxed);
    let wifi = crate::drivers::iwl::link_mac();
    let want_wifi = match wifi {
        Some(_) => forced || !n.nic.link_up(),
        // card busy (a Wi-Fi command runs): keep what we have
        None if n.on_wifi && crate::drivers::iwl::busy() => true,
        None => false,
    };
    if want_wifi != n.on_wifi {
        switch_uplink(n, want_wifi, wifi);
    }
    if n.on_wifi {
        let (iface, sockets) = (&mut n.iface, &mut n.sockets);
        crate::drivers::iwl::with_link(|c| {
            c.poll_link();
            if c.linked() {
                iface.poll(t, &mut Dev::Wifi(c), sockets);
            }
        });
    } else {
        n.iface.poll(t, &mut Dev::Eth(&mut n.nic), &mut n.sockets);
    }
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
    if n.ip.is_none() && !n.on_wifi && !n.nic.promisc && ms > n.eth_since + 15_000 && n.nic.link_up() {
        n.nic.set_promisc(true);
        crate::warn!("net: no DHCP lease after 15 s (rx {} tx {} pkts); receive filter opened", n.nic.rx_packets, n.nic.tx_packets);
        crate::info!("net: {}", n.nic.regs());
    }
    // transmitter stuck (frames queued, none completed): restart it
    let stall = if n.on_wifi { 0 } else { n.nic.tx_stalled_ms() };
    if stall > 3000 && n.nic.tx_recoveries < 5 {
        crate::warn!("net: transmit stalled for {} ms (hw sent {} of {}), restarting the transmitter", stall, n.nic.tx_done, n.nic.tx_packets);
        crate::info!("net: {}", n.nic.regs());
        n.nic.recover_tx();
    }
    let Some(dh) = n.dhcp else { return };
    let ev = match n.sockets.get_mut::<dhcpv4::Socket>(dh).poll() {
        Some(dhcpv4::Event::Configured(c)) => Some(Some((c.address, c.router, c.dns_servers.iter().cloned().collect::<Vec<_>>()))),
        Some(dhcpv4::Event::Deconfigured) => Some(None),
        None => None,
    };
    match ev {
        Some(Some((address, router, dns_servers))) => {
            apply(n, address, router, dns_servers);
            n.dhcp_bound = true;
            crate::info!("net: DHCP {} gw {:?} dns {:?}", address, router, n.dns_servers);
        }
        Some(None) if !n.dhcp_bound => {} // initial reset / carried-over lease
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
        (h, n.sockets.get_mut::<dns::Socket>(h).start_query(cx, name, smoltcp::wire::DnsQueryType::A).map_err(|_| NetError::DnsFailed)?)
    };
    let (qh, q) = q;
    let deadline = crate::time::uptime_ms() + 8000;
    core::future::poll_fn(|_| {
        let mut g = NET.lock();
        let Some(n) = g.as_mut() else { return core::task::Poll::Ready(Err(NetError::NoNetwork)) };
        // the DNS socket was replaced (new DHCP lease): the query is gone
        if n.dns != Some(qh) {
            return core::task::Poll::Ready(Err(NetError::DnsFailed));
        }
        match n.sockets.get_mut::<dns::Socket>(qh).get_query_result(q) {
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

/// ICMP echo: proves the whole path (ARP, transmit, receive) end to end.
pub async fn ping(target: &str, count: u16) -> Vec<String> {
    use smoltcp::phy::ChecksumCapabilities;
    use smoltcp::socket::icmp;
    use smoltcp::wire::{Icmpv4Packet, Icmpv4Repr};
    let ip = match resolve(target).await {
        Ok(ip) => ip,
        Err(e) => return vec![format!("{}: {}", target, e)],
    };
    let ident = (crate::sys::rng::u64() & 0xffff) as u16;
    let h = {
        let mut g = NET.lock();
        let Some(n) = g.as_mut() else { return vec!["no network adapter".into()] };
        let mut s = icmp::Socket::new(
            icmp::PacketBuffer::new(vec![icmp::PacketMetadata::EMPTY; 8], vec![0u8; 2048]),
            icmp::PacketBuffer::new(vec![icmp::PacketMetadata::EMPTY; 8], vec![0u8; 2048]),
        );
        if s.bind(icmp::Endpoint::Ident(ident)).is_err() {
            return vec!["could not open an ICMP socket".into()];
        }
        n.sockets.add(s)
    };
    let mut out = Vec::new();
    let mut got = 0;
    for seq in 0..count {
        let data = [0x41u8; 32];
        let repr = Icmpv4Repr::EchoRequest { ident, seq_no: seq, data: &data };
        let t0 = crate::time::uptime_ms();
        {
            let mut g = NET.lock();
            let Some(n) = g.as_mut() else { break };
            let s = n.sockets.get_mut::<icmp::Socket>(h);
            if let Ok(buf) = s.send(repr.buffer_len(), IpAddress::Ipv4(ip)) {
                repr.emit(&mut Icmpv4Packet::new_unchecked(buf), &ChecksumCapabilities::default());
            }
        }
        let reply = core::future::poll_fn(|_| {
            let mut g = NET.lock();
            let Some(n) = g.as_mut() else { return core::task::Poll::Ready(false) };
            let s = n.sockets.get_mut::<icmp::Socket>(h);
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
            out.push(format!("reply from {}: seq {} time {} ms", ip, seq, ms));
            // pace one per second
            let next = t0 + 1000;
            while crate::time::uptime_ms() < next {
                crate::sys::task::yield_now().await;
            }
        } else {
            out.push(format!("no reply from {} (seq {})", ip, seq));
        }
    }
    if let Some(n) = NET.lock().as_mut() {
        n.sockets.remove(h);
    }
    out.push(format!("{} of {} replies", got, count));
    out
}

/// Set the wall clock from an NTP server (SNTP, one query). The firmware
/// clock is only a fallback: on the target machine it was years off.
pub async fn ntp_sync() -> Result<i64, NetError> {
    use smoltcp::socket::udp;
    let server = resolve("pool.ntp.org").await?;
    let h = {
        let mut g = NET.lock();
        let n = g.as_mut().ok_or(NetError::NoNetwork)?;
        let mut s = udp::Socket::new(
            udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 4], vec![0u8; 1024]),
            udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 4], vec![0u8; 1024]),
        );
        let port = 40000 + (crate::sys::rng::u64() % 20000) as u16;
        s.bind(port).map_err(|_| NetError::ConnectFailed)?;
        n.sockets.add(s)
    };
    let mut req = [0u8; 48];
    req[0] = 0x23; // LI 0, version 4, client
    let t0 = crate::time::uptime_ms();
    {
        let mut g = NET.lock();
        let n = g.as_mut().ok_or(NetError::NoNetwork)?;
        let _ = n.sockets.get_mut::<udp::Socket>(h).send_slice(&req, (IpAddress::Ipv4(server), 123));
    }
    let r = core::future::poll_fn(|_| {
        let mut g = NET.lock();
        let Some(n) = g.as_mut() else { return core::task::Poll::Ready(Err(NetError::NoNetwork)) };
        let s = n.sockets.get_mut::<udp::Socket>(h);
        let mut buf = [0u8; 128];
        if let Ok((len, _)) = s.recv_slice(&mut buf) {
            if len >= 48 && buf[0] & 0x07 == 4 {
                let secs = u32::from_be_bytes([buf[40], buf[41], buf[42], buf[43]]) as u64;
                return core::task::Poll::Ready(Ok(secs));
            }
        }
        if crate::time::uptime_ms() > t0 + 3000 {
            core::task::Poll::Ready(Err(NetError::Timeout))
        } else {
            core::task::Poll::Pending
        }
    })
    .await;
    if let Some(n) = NET.lock().as_mut() {
        n.sockets.remove(h);
    }
    let ntp = r?;
    let rtt = (crate::time::uptime_ms() - t0) / 2;
    let unix = ntp.saturating_sub(2_208_988_800) + rtt / 1000;
    let before = crate::time::wall_now() as i64;
    crate::time::WALL_AT_BOOT.store(unix.saturating_sub(crate::time::uptime_ms() / 1000), Ordering::Relaxed);
    Ok(unix as i64 - before)
}

static NTP_STARTED: AtomicBool = AtomicBool::new(false);

/// Sync again (Settings > Date & time).
pub fn resync_time() {
    NTP_STARTED.store(false, Ordering::Relaxed);
}

/// Called from the main loop: sync the clock once the network is up.
pub fn maybe_sync_time() {
    if !is_up() || NTP_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    if crate::sys::config::get("ntp").map(|v| v == "off").unwrap_or(false) {
        return;
    }
    crate::sys::task::spawn("ntp", async {
        for attempt in 0..3 {
            match ntp_sync().await {
                Ok(delta) => {
                    crate::info!("time: synced from pool.ntp.org (clock moved {} s)", delta);
                    return;
                }
                Err(e) => crate::warn!("time: NTP attempt {} failed: {}", attempt + 1, e),
            }
        }
    });
}

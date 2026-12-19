// juhan: net
// The Networking Juhan's engine. needs() asks AI-OS for live probes (the
// kernel runs them, bounded: "net" (this computer's link, address,
// gateway, DNS), "dns:HOST", "ping:HOST", "tcp:HOST:PORT",
// "http:HOST"); answer() then reports from them, or from the tables
// (ports, HTTP status codes, private ranges, Wi-Fi rates) and the subnet
// calculator. A probe result is {ok, ms, ...} or {ok: false, error}.
// test: eq(needs("What is my IP address?", "en"), ["net"])
// test: eq(needs("Can this computer reach example.com?", "en"), ["net", "dns:example.com", "tcp:example.com:443"])
// test: eq(needs("Is the internet working right now?", "en"), ["net", "ping:gw", "dns:example.com", "http:example.com"])
// test: eq(needs("How long does a round trip to 1.1.1.1 take from this computer?", "en"), ["net", "ping:1.1.1.1"])
// test: eq(needs("Which port does HTTPS use?", "en"), [])
// test: answer("What is my IP address?", "en", {probes: {net: NET}}) === "This computer's address is 10.0.0.23/24 (Ethernet); gateway 10.0.0.1, DNS 10.0.0.1."
// test: answer("Mis on minu vaikelüüs (gateway)?", "et", {probes: {net: NET}}).includes("10.0.0.1")
// test: answer("Which DNS server does this computer use?", "en", {probes: {net: NET}}).includes("10.0.0.1")
// test: answer("Is the internet working right now?", "en", {probes: {net: NET, "ping:gw": {ok: true, ms: 1, avg_ms: 0.6}, "dns:example.com": {ok: true, ip: "93.184.215.14", ms: 21}, "http:example.com": {ok: true, status: 200, ms: 180}}}).startsWith("Yes")
// test: answer("Is the internet working right now?", "en", {probes: {net: NET, "ping:gw": {ok: true, avg_ms: 0.6}, "dns:example.com": {ok: false, error: "timeout"}, "http:example.com": {ok: false, error: "no address"}}}).includes("DNS")
// test: answer("A train has 8 cars with 64 seats each. 3/4 of the seats are taken. How many passengers remain?", "en", {probes: {}}) === null
// test: answer("How many usable hosts does a /26 network have?", "en", {probes: {}}).startsWith("A /26")
// test: answer("How many hosts in 192.168.0.0/22?", "en", {probes: {}}).includes("1022")
// test: answer("Internet ei tööta", "et", {probes: {net: {up: false, link: "Ethernet link down (no cable); Wi-Fi: not connected"}}}).includes("kaabel")
// test: answer("Can this computer reach example.com?", "en", {probes: {net: NET, "dns:example.com": {ok: true, ip: "93.184.215.14", ms: 20}, "tcp:example.com:443": {ok: true, ms: 95}}}).startsWith("Yes")
// test: answer("What is the IP address of example.com?", "en", {probes: {net: NET, "dns:example.com": {ok: true, ip: "93.184.215.14", ms: 20}}}).includes("93.184.215.14")
// test: answer("How long does a round trip to 1.1.1.1 take from this computer?", "en", {probes: {net: NET, "ping:1.1.1.1": {ok: true, sent: 4, received: 4, avg_ms: 12.4, min_ms: 11, max_ms: 14}}}).includes("12.4 ms")
// test: answer("Which port does HTTPS use?", "en", {}).includes("443")
// test: answer("Milline port on SSH jaoks?", "et", {}).includes("22")
// test: answer("Mis port on DNS-il?", "et", {}).includes("53")
// test: answer("Mis teenus kasutab porti 5432?", "et", {}).includes("POSTGRES")
// test: answer("What runs on port 3389?", "en", {}).includes("RDP")
// test: answer("How many usable host addresses does a /26 network have?", "en", {}).includes("62")
// test: answer("What is the network address and broadcast address of 192.168.10.77/27?", "en", {}).includes("192.168.10.64")
// test: answer("What is the network address and broadcast address of 192.168.10.77/27?", "en", {}).includes("192.168.10.95")
// test: answer("Is 10.0.5.20 in the subnet 10.0.4.0/23?", "en", {}).startsWith("Yes")
// test: answer("Is 10.0.6.20 in the subnet 10.0.4.0/23?", "en", {}).startsWith("No")
// test: answer("What is the subnet mask for /20?", "en", {}).includes("255.255.240.0")
// test: answer("What prefix is the mask 255.255.255.192?", "en", {}).includes("/26")
// test: answer("What does HTTP status code 503 mean?", "en", {}).includes("Service Unavailable")
// test: answer("What does HTTP status 301 mean?", "en", {}).includes("Moved Permanently")
// test: answer("Is 172.20.1.1 a private IP address?", "en", {}).startsWith("Yes")
// test: answer("Is 8.8.8.8 a private IP address?", "en", {}).startsWith("No")
// test: needs("Is 192.168.50.1 a private address?", "en").length === 0
// test: answer("is this computer connected with wifi or cable?", "en", {probes: {net: {up: true, link: "Ethernet 100 Mbit/s", ip: "10.0.0.23", prefix: 24, gateway: "10.0.0.1", dns: "10.0.0.1", wifi: true, cable: true}}}).startsWith("Over the cable: Ethernet 100 Mbit/s carries the traffic (10.0.0.23); Wi-Fi is connected as well")
// test: eq(needs("Kas arvuti on ühendatud Wi-Fi või kaabliga?", "et"), ["net"])
// test: answer("Kas arvuti on ühendatud Wi-Fi või kaabliga?", "et", {probes: {net: {up: true, link: "Wi-Fi", ip: "10.0.0.23", prefix: 24, gateway: "10.0.0.1", dns: "10.0.0.1", wifi: true, cable: false}}}).startsWith("Wi-Fi kaudu")
// test: answer("Which protocol does ping use?", "en", {}).includes("ICMP")
// test: answer("What is the maximum data rate of 802.11n with one spatial stream at 40 MHz and short guard interval?", "en", {}).includes("150")
// test: answer("What does DHCP do?", "en", {}) === null
// test: facts("What does DHCP do?", "en", {}).some(f => f.includes("67"))
// test: check("Which port does HTTPS use?", "HTTPS uses port 80.", "en", {}) !== null
// test: check("Which port does HTTPS use?", "HTTPS uses port 443.", "en", {}) === null

var NET = { up: true, link: "Ethernet", ip: "10.0.0.23", prefix: 24, gateway: "10.0.0.1", dns: "10.0.0.1" };

function et(lang) { return lang === "et"; }
function say(lang, en, ee) { return et(lang) ? ee : en; }

// ---------------------------------------------------------------- tables
// service -> [port(s), transport, note]; well-known assignments (IANA)
var PORTS = [
  ["ftp", "21", "TCP", "file transfer (control; data on 20)"], ["ssh", "22", "TCP", "secure shell, also SFTP and SCP"], ["telnet", "23", "TCP", "unencrypted remote terminal"],
  ["smtp", "25", "TCP", "mail between servers (587 for submission, 465 with TLS)"], ["dns", "53", "UDP and TCP", "name resolution (DNS over TLS: 853)"], ["dhcp", "67, 68", "UDP", "67 server, 68 client"],
  ["tftp", "69", "UDP", "trivial file transfer"], ["http", "80", "TCP", "web, unencrypted"], ["kerberos", "88", "TCP and UDP", "authentication"], ["pop3", "110", "TCP", "mail retrieval (995 with TLS)"],
  ["ntp", "123", "UDP", "time synchronisation"], ["netbios", "137-139", "TCP and UDP", "Windows name and session services"], ["imap", "143", "TCP", "mail access (993 with TLS)"],
  ["snmp", "161, 162", "UDP", "device monitoring (162 traps)"], ["ldap", "389", "TCP", "directory (636 with TLS)"], ["https", "443", "TCP (HTTP/3: UDP)", "web over TLS"],
  ["smb", "445", "TCP", "Windows file sharing"], ["smtps", "465", "TCP", "SMTP with implicit TLS"], ["syslog", "514", "UDP", "system logging"], ["submission", "587", "TCP", "mail submission"],
  ["ipp", "631", "TCP", "printing (CUPS)"], ["ldaps", "636", "TCP", "LDAP over TLS"], ["dot", "853", "TCP", "DNS over TLS"], ["imaps", "993", "TCP", "IMAP over TLS"], ["pop3s", "995", "TCP", "POP3 over TLS"],
  ["openvpn", "1194", "UDP", "OpenVPN"], ["mssql", "1433", "TCP", "Microsoft SQL Server"], ["mqtt", "1883", "TCP", "MQTT (8883 with TLS)"], ["nfs", "2049", "TCP and UDP", "network file system"],
  ["mysql", "3306", "TCP", "MySQL and MariaDB"], ["rdp", "3389", "TCP", "Remote Desktop"], ["stun", "3478", "UDP", "STUN/TURN"], ["postgresql", "5432", "TCP", "PostgreSQL"],
  ["mdns", "5353", "UDP", "multicast DNS (Bonjour, Avahi)"], ["vnc", "5900", "TCP", "VNC remote desktop"], ["redis", "6379", "TCP", "Redis"], ["home assistant", "8123", "TCP", "Home Assistant web UI"],
  ["http-alt", "8080", "TCP", "alternative HTTP, proxies"], ["mqtts", "8883", "TCP", "MQTT over TLS"], ["wireguard", "51820", "UDP", "WireGuard (default)"], ["aios", "7700", "TCP", "AI-OS remote development service"],
];
var NAMES = { "secure shell": "ssh", "web": "https", "remote desktop": "rdp", "postgres": "postgresql", "mariadb": "mysql", "e-mail": "smtp", "email": "smtp", "time": "ntp", "domain name": "dns", "nimeserver": "dns" };
// RFC 9110 and common extensions
var HTTP = { 100: "Continue", 101: "Switching Protocols", 200: "OK", 201: "Created", 202: "Accepted", 204: "No Content", 206: "Partial Content",
  301: "Moved Permanently", 302: "Found (temporary redirect)", 303: "See Other", 304: "Not Modified", 307: "Temporary Redirect", 308: "Permanent Redirect",
  400: "Bad Request", 401: "Unauthorized (authentication needed)", 403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 406: "Not Acceptable", 408: "Request Timeout",
  409: "Conflict", 410: "Gone", 411: "Length Required", 413: "Content Too Large", 414: "URI Too Long", 415: "Unsupported Media Type", 418: "I'm a teapot (RFC 2324 joke)",
  422: "Unprocessable Content", 425: "Too Early", 426: "Upgrade Required", 429: "Too Many Requests", 431: "Request Header Fields Too Large", 451: "Unavailable For Legal Reasons",
  500: "Internal Server Error", 501: "Not Implemented", 502: "Bad Gateway", 503: "Service Unavailable", 504: "Gateway Timeout", 505: "HTTP Version Not Supported", 511: "Network Authentication Required" };
var HTTP_NOTE = { 301: "the resource has a new permanent URL (in Location); clients and search engines should use it", 302: "the resource is temporarily at another URL", 304: "the cached copy is still valid",
  401: "the request needs valid credentials", 403: "the server understood but refuses (permissions)", 404: "nothing exists at this URL", 429: "rate limited: retry later (see Retry-After)",
  500: "the server failed while handling the request", 502: "a proxy or gateway got an invalid answer from the server behind it", 503: "the server is temporarily unable to handle the request (overloaded or in maintenance); retry later, see Retry-After", 504: "a proxy or gateway did not get an answer in time" };
var PROTO = [
  [/\bping\b/, "ping uses ICMP (echo request and echo reply, ICMP types 8 and 0); it has no ports.", "ping kasutab ICMP-d (echo request ja echo reply); porte sellel ei ole."],
  [/\btraceroute\b/, "traceroute sends packets with increasing TTL (UDP on Linux, ICMP on Windows tracert) and lists the routers that answer with ICMP Time Exceeded.", "traceroute saadab kasvava TTL-iga pakette ja näitab ruutereid, mis vastavad ICMP Time Exceeded teatega."],
];
// maximum PHY rates in Mbit/s
var WIFI = [
  [/802\.11n|wi-?fi 4|\bht\b/, function (ss, mhz, sgi) { const base = mhz >= 40 ? 135 : 65; return base * (sgi ? 10 / 9 : 1) * ss; }],
  [/802\.11ac|wi-?fi 5|\bvht\b/, function (ss, mhz, sgi) { const base = { 20: 78, 40: 180, 80: 390, 160: 780 }[mhz] || 390; return base * (sgi ? 10 / 9 : 1) * ss; }],
  [/802\.11ax|wi-?fi 6/, function (ss, mhz) { const base = { 20: 143.4, 40: 286.8, 80: 600.5, 160: 1201 }[mhz] || 600.5; return base * ss; }],
];

// ---------------------------------------------------------------- IPv4
function ip2n(s) { const p = String(s).split(".").map(Number); if (p.length !== 4 || p.some(x => !(x >= 0 && x <= 255))) return null; return ((p[0] << 24) >>> 0) + (p[1] << 16) + (p[2] << 8) + p[3]; }
function n2ip(n) { return [n >>> 24, (n >>> 16) & 255, (n >>> 8) & 255, n & 255].join("."); }
function mask(bits) { return bits === 0 ? 0 : (0xffffffff << (32 - bits)) >>> 0; }
function prefixOf(m) { const n = ip2n(m); if (n === null) return null; const b = n.toString(2).padStart(32, "0"); return /^1*0*$/.test(b) ? b.indexOf("0") < 0 ? 32 : b.indexOf("0") : null; }
var IPRE = "(\\d{1,3}(?:\\.\\d{1,3}){3})";
function isPrivate(n) {
  const r = [["10.0.0.0", 8, "private (RFC 1918)"], ["172.16.0.0", 12, "private (RFC 1918)"], ["192.168.0.0", 16, "private (RFC 1918)"], ["127.0.0.0", 8, "loopback"], ["169.254.0.0", 16, "link-local (no DHCP answer)"], ["100.64.0.0", 10, "carrier-grade NAT (RFC 6598)"]];
  for (const [b, p, what] of r) if (((n & mask(p)) >>> 0) === ip2n(b)) return [b + "/" + p, what];
  return null;
}

// ---------------------------------------------------------------- probes
function host(q) {
  const m = String(q).match(/\b((?:[a-z0-9-]+\.)+[a-z]{2,})\b/i);
  if (m && !/^\d/.test(m[1])) return m[1].toLowerCase();
  const i = String(q).match(new RegExp("\\b" + IPRE + "\\b"));
  return i ? i[1] : null;
}
function needs(q, lang) {
  const l = String(q).toLowerCase(), h = host(q);
  const mine = /\b(my|this computer|this machine|minu|mu|selle arvuti)\b/.test(l) || /^(what|which|mis|milline)\b.*\b(ip|gateway|lüüs|dns server)\b/.test(l) && !h;
  if (/round trip|latency|\bping\b.*\d|ms\b.*\b(to|kuni)\b|viivitus/.test(l) && h) return ["net", "ping:" + h];
  if (/internet|veeb/.test(l) && /(work|up|down|online|töötab|ei tööta|ühendus|connected)/.test(l)) return ["net", "ping:gw", "dns:example.com", "http:example.com"];
  if (h && /reach|connect|up\b|online|respond|kättesaadav|ühendu|ligi|vastab/.test(l)) return ["net", "dns:" + h, "tcp:" + h + ":443"];
  // an address literal needs no lookup, and "is X private?" is a range question
  if (h && /\bip\b|address|aadress|resolve|lahenda/.test(l) && !/subnet|\/\d|private|public|privaat|avalik|internal|sisevõrgu/.test(l) && !/^\d+(\.\d+){3}$/.test(h)) return ["net", "dns:" + h];
  if (mine && /\bip\b|address|aadress|gateway|lüüs|dns|network|võrk|connected|ühendatud/.test(l)) return ["net"];
  if (/wi-?fi|wlan|wireless|traadita/.test(l) && /cable|kaab|ethernet|juhtme/.test(l) && /computer|machine|arvuti|connected|ühendatud|using|kasuta/.test(l)) return ["net"];
  return [];
}

// ---------------------------------------------------------------- answer
function netLine(n, lang) {
  return say(lang, "This computer's address is " + n.ip + "/" + n.prefix + " (" + n.link + "); gateway " + n.gateway + ", DNS " + n.dns + ".",
    "Selle arvuti aadress on " + n.ip + "/" + n.prefix + " (" + n.link + "); vaikelüüs " + n.gateway + ", DNS " + n.dns + ".");
}

function answer(q, lang, ctx) {
  const s = String(q), l = s.toLowerCase(), P = (ctx && ctx.probes) || {}, n = P.net;
  let m;
  // ---- live state
  if (n && !n.up && /internet|network|võrk|ühendus|wifi|wi-fi|ethernet/.test(l)) {
    return say(lang, "This computer has no network connection: " + n.link + ". Check the cable (or connect to Wi-Fi in Settings > Wi-Fi).",
      "Sellel arvutil ei ole võrguühendust: " + n.link + ". Kontrolli võrgukaablit (kaabel peab olema ühendatud) või ühenda Wi-Fi-ga: Seaded > Wi-Fi.");
  }
  if (P["ping:gw"] || P["http:example.com"]) {
    const g = P["ping:gw"] || {}, d = P["dns:example.com"] || {}, h = P["http:example.com"] || {};
    if (h.ok) return say(lang, "Yes, the internet works: gateway " + (g.ok ? "answers in " + g.avg_ms + " ms" : "does not answer ping (some routers ignore it)") + ", DNS resolves example.com in " + d.ms + " ms, and https://example.com answers " + h.status + " in " + h.ms + " ms.",
      "Jah, internet töötab: lüüs " + (g.ok ? "vastab " + g.avg_ms + " ms-ga" : "ei vasta pingile") + ", DNS leiab example.com " + d.ms + " ms-ga ja https://example.com vastab " + h.status + " (" + h.ms + " ms).");
    if (!g.ok && !d.ok) return say(lang, "No: the gateway " + n.gateway + " does not answer and DNS fails. The problem is between this computer and the router: check the router and the cable or Wi-Fi.", "Ei: lüüs " + n.gateway + " ei vasta ja DNS ei tööta. Viga on arvuti ja ruuteri vahel: kontrolli ruuterit ning kaablit või Wi-Fi-t.");
    if (!d.ok) return say(lang, "Not fully: the gateway answers, but DNS fails (" + d.error + "), so names do not resolve. Check the DNS server " + n.dns + " (the router's DNS) or the provider.", "Mitte täielikult: lüüs vastab, kuid DNS ei tööta (" + d.error + "), seega nimesid ei lahendata. Kontrolli DNS-serverit " + n.dns + ".");
    return say(lang, "Not fully: the gateway and DNS work, but https://example.com does not answer (" + h.error + "). The router's internet connection or the provider is the likely problem.", "Mitte täielikult: lüüs ja DNS töötavad, kuid https://example.com ei vasta (" + h.error + "). Tõenäoliselt on viga ruuteri internetiühenduses või teenusepakkujas.");
  }
  for (const k in P) {
    if (k.startsWith("tcp:")) {
      const hh = k.split(":")[1], d = P["dns:" + hh] || {}, t = P[k];
      if (t.ok) return say(lang, "Yes, " + hh + " is reachable: it resolves to " + (d.ip || hh) + " and accepts a connection on port " + k.split(":")[2] + " in " + t.ms + " ms.", "Jah, " + hh + " on kättesaadav: aadress " + (d.ip || hh) + ", port " + k.split(":")[2] + " vastab " + t.ms + " ms-ga.");
      if (!d.ok && /[a-z]/i.test(hh)) return say(lang, "No: the name " + hh + " does not resolve (" + d.error + ").", "Ei: nime " + hh + " ei õnnestu lahendada (" + d.error + ").");
      return say(lang, "No: " + hh + " (" + (d.ip || hh) + ") does not accept a connection on port " + k.split(":")[2] + " (" + t.error + ").", "Ei: " + hh + " ei võta porti " + k.split(":")[2] + " ühendust vastu (" + t.error + ").");
    }
    if (k.startsWith("ping:") && k !== "ping:gw") {
      const p = P[k], hh = k.slice(5);
      if (p.ok) return say(lang, "The round trip to " + hh + " takes " + p.avg_ms + " ms on average (" + p.received + "/" + p.sent + " replies, " + p.min_ms + "-" + p.max_ms + " ms).", "Edasi-tagasi aeg " + hh + "-ni on keskmiselt " + p.avg_ms + " ms (" + p.received + "/" + p.sent + " vastust).");
      return say(lang, hh + " does not answer ping (" + (p.error || "no replies") + "); some hosts block ICMP.", hh + " ei vasta pingile (" + (p.error || "vastuseid pole") + ").");
    }
  }
  for (const k in P) {
    if (k.startsWith("dns:")) {
      const d = P[k], hh = k.slice(4);
      return d.ok ? say(lang, hh + " resolves to " + d.ip + " (DNS answered in " + d.ms + " ms).", hh + " aadress on " + d.ip + " (DNS vastas " + d.ms + " ms-ga).")
                  : say(lang, hh + " does not resolve: " + d.error + ".", hh + " nime ei õnnestunud lahendada: " + d.error + ".");
    }
  }
  if (n && n.up && /wi-?fi|wlan|wireless|traadita|cable|kaab|ethernet|juhtme/.test(l) && /connect|ühend|using|kasuta|via|or\b|või\b/.test(l)) {
    const wifiMain = /wi-?fi/i.test(n.link);
    const en = wifiMain ? "Over Wi-Fi: the traffic goes through the wireless card (" + n.ip + ")" + (n.cable ? "; the cable has a link too." : "; no cable is connected.")
                        : "Over the cable: " + n.link + " carries the traffic (" + n.ip + ")" + (n.wifi ? "; Wi-Fi is connected as well, as a standby." : "; Wi-Fi is not connected.");
    const ee = wifiMain ? "Wi-Fi kaudu: liiklus käib traadita kaardi kaudu (" + n.ip + ")" + (n.cable ? "; ka kaablil on ühendus." : "; kaablit pole ühendatud.")
                        : "Kaabli kaudu: liiklus käib " + n.link + " kaudu (" + n.ip + ")" + (n.wifi ? "; Wi-Fi on samuti ühendatud, varuks." : "; Wi-Fi pole ühendatud.");
    return say(lang, en, ee);
  }
  if (n && n.up) {
    if (/gateway|lüüs/.test(l)) return say(lang, "The default gateway is " + n.gateway + " (" + n.link + ").", "Vaikelüüs on " + n.gateway + " (" + n.link + ").");
    if (/dns/.test(l)) return say(lang, "This computer uses the DNS server " + n.dns + ".", "See arvuti kasutab DNS-serverit " + n.dns + ".");
    if (/\bip\b|address|aadress|connected|ühendatud|network|võrk/.test(l)) return netLine(n, lang);
  }
  // ---- subnets
  if ((m = l.match(new RegExp(IPRE + "\\s+(?:in|within|inside|belong to|part of|kuulub|on)?\\s*(?:the\\s+)?(?:subnet|network|alamvõrku|võrku)?\\s*(?:\\w+\\s+)?" + IPRE + "\\/(\\d{1,2})")))) {
    const a = ip2n(m[1]), net = ip2n(m[2]), b = Number(m[3]);
    if (a !== null && net !== null && b <= 32) {
      const inside = ((a & mask(b)) >>> 0) === ((net & mask(b)) >>> 0);
      const range = n2ip((net & mask(b)) >>> 0) + " - " + n2ip(((net & mask(b)) | (~mask(b) >>> 0)) >>> 0);
      return inside ? say(lang, "Yes, " + m[1] + " is in " + m[2] + "/" + b + " (" + range + ").", "Jah, " + m[1] + " kuulub võrku " + m[2] + "/" + b + " (" + range + ").")
                    : say(lang, "No, " + m[1] + " is not in " + m[2] + "/" + b + " (" + range + ").", "Ei, " + m[1] + " ei kuulu võrku " + m[2] + "/" + b + " (" + range + ").");
    }
  }
  if ((m = l.match(new RegExp(IPRE + "\\/(\\d{1,2})")))) {
    const a = ip2n(m[1]), b = Number(m[2]);
    if (a !== null && b <= 32) {
      const nw = (a & mask(b)) >>> 0, bc = (nw | (~mask(b) >>> 0)) >>> 0, hosts = b >= 31 ? (b === 31 ? 2 : 1) : Math.pow(2, 32 - b) - 2;
      return say(lang, m[1] + "/" + b + ": network " + n2ip(nw) + ", broadcast " + n2ip(bc) + ", mask " + n2ip(mask(b)) + ", hosts " + n2ip(nw + 1) + " - " + n2ip(bc - 1) + " (" + hosts + " usable).",
        m[1] + "/" + b + ": võrguaadress " + n2ip(nw) + ", broadcast " + n2ip(bc) + ", mask " + n2ip(mask(b)) + ", hostid " + n2ip(nw + 1) + " - " + n2ip(bc - 1) + " (" + hosts + " kasutatavat).");
    }
  }
  if ((m = l.match(/(?:(?:^|[\s(])\/|\d\.\d+\/|prefix\s+)(\d{1,2})\b/)) && /host|address|aadress|mask|subnet|alamvõrk|network|võrk|ip\b/.test(l)) {
    const b = Number(m[1]);
    if (b <= 32) {
      const hosts = b >= 31 ? (b === 31 ? 2 : 1) : Math.pow(2, 32 - b) - 2;
      if (/mask/.test(l)) return say(lang, "/" + b + " = subnet mask " + n2ip(mask(b)) + " (" + hosts + " usable hosts).", "/" + b + " = alamvõrgu mask " + n2ip(mask(b)) + " (" + hosts + " kasutatavat hosti).");
      return say(lang, "A /" + b + " network has " + Math.pow(2, 32 - b) + " addresses, " + hosts + " usable for hosts (without the network and broadcast address); mask " + n2ip(mask(b)) + ".", "/" + b + " võrgus on " + Math.pow(2, 32 - b) + " aadressi, neist " + hosts + " hostidele; mask " + n2ip(mask(b)) + ".");
    }
  }
  if ((m = l.match(new RegExp("mask\\D*" + IPRE))) || (m = l.match(new RegExp(IPRE + "\\D*(?:prefix|cidr)")))) {
    const p = prefixOf(m[1]);
    if (p !== null) return say(lang, "The mask " + m[1] + " is /" + p + " (" + (p >= 31 ? 0 : Math.pow(2, 32 - p) - 2) + " usable hosts).", "Mask " + m[1] + " on /" + p + ".");
  }
  if ((m = l.match(new RegExp(IPRE))) && /private|public|privaat|avalik|internal|sisevõrgu/.test(l)) {
    const a = ip2n(m[1]);
    if (a !== null) {
      const r = isPrivate(a);
      return r ? say(lang, "Yes, " + m[1] + " is " + r[1] + " (in " + r[0] + "); it is not routed on the internet.", "Jah, " + m[1] + " on " + r[1] + " aadress (" + r[0] + ").")
               : say(lang, "No, " + m[1] + " is a public address.", "Ei, " + m[1] + " on avalik aadress.");
    }
  }
  // ---- HTTP status
  if ((m = l.match(/\b([1-5]\d\d)\b/)) && /http|status|code|kood|olek|viga|error/.test(l) && HTTP[m[1]]) {
    return "HTTP " + m[1] + " " + HTTP[m[1]] + (HTTP_NOTE[m[1]] ? ": " + HTTP_NOTE[m[1]] + "." : ".");
  }
  // ---- ports
  if (/\bport/.test(l)) {
    if ((m = l.match(/port\w*\s*(\d{2,5})|(\d{2,5})\s*port/))) {
      const p = m[1] || m[2], rows = PORTS.filter(r => r[1].split(/[,\- ]+/).includes(p));
      if (rows.length) return say(lang, "Port " + p + " is " + rows.map(r => r[0].toUpperCase() + " (" + r[2] + ", " + r[3] + ")").join("; ") + ".", "Port " + p + ": " + rows.map(r => r[0].toUpperCase() + " (" + r[2] + ")").join("; ") + ".");
    }
    let svc = null;
    for (const k in NAMES) if (l.includes(k)) svc = NAMES[k];
    const words = l.replace(/-\w+/g, "").match(/[a-z0-9]+/g) || [];
    for (const r of PORTS) if (words.includes(r[0]) || l.includes(r[0] + "-") || l.includes(r[0] + " ")) { if (!svc || r[0].length > svc.length) svc = r[0]; }
    const r = PORTS.find(x => x[0] === svc);
    if (r) return say(lang, r[0].toUpperCase() + " uses port " + r[1] + " (" + r[2] + "; " + r[3] + ").", r[0].toUpperCase() + " kasutab porti " + r[1] + " (" + r[2] + ").");
  }
  for (const [re, en, ee] of PROTO) if (re.test(l) && /protocol|protokoll|use|kasuta|how|kuidas/.test(l)) return say(lang, en, ee);
  // ---- Wi-Fi rates
  for (const [re, f] of WIFI) {
    if (re.test(l) && /rate|speed|kiirus|mbit|max/.test(l)) {
      const ss = (m = l.match(/(\d|one|two|three|four)\s+(?:spatial\s+)?streams?/)) ? ({ one: 1, two: 2, three: 3, four: 4 }[m[1]] || Number(m[1])) : 1;
      const mhz = (m = l.match(/(20|40|80|160)\s*mhz/)) ? Number(m[1]) : 20;
      const sgi = /short guard|sgi|lühike/.test(l);
      const r = f(ss, mhz, sgi);
      return say(lang, "Maximum PHY rate: " + Math.round(r * 10) / 10 + " Mbit/s (" + ss + " stream" + (ss > 1 ? "s" : "") + ", " + mhz + " MHz" + (sgi ? ", short guard interval" : "") + "); real throughput is about 60% of that.", "Suurim füüsilise kihi kiirus: " + Math.round(r * 10) / 10 + " Mbit/s; tegelik läbilaskevõime on umbes 60% sellest.");
    }
  }
  return null;
}

// Table rows that fit a question the engine does not answer.
function facts(q, lang) {
  const l = String(q).toLowerCase(), out = [];
  for (const r of PORTS) if (new RegExp("\\b" + r[0] + "\\b").test(l)) out.push(r[0].toUpperCase() + ": port " + r[1] + " (" + r[2] + "; " + r[3] + ")");
  return out.slice(0, 4);
}

// A port claimed for a service in the table must be its port.
function check(q, a, lang) {
  const l = String(q).toLowerCase(), t = String(a).toLowerCase();
  for (const r of PORTS) {
    if (!new RegExp("\\b" + r[0] + "\\b").test(l)) continue;
    const m = t.match(/port\s*(\d{2,5})/);
    if (m && !r[1].split(/[,\- ]+/).includes(m[1]) && !t.includes(r[1].split(",")[0])) return r[0].toUpperCase() + " uses port " + r[1] + ", not " + m[1];
  }
  return null;
}

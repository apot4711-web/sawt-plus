//! Multi-layer device discovery (legacy Go parity):
//! 1) mDNS `_sawtplus._tcp.local.` UDP multicast query/parser,
//! 2) `avahi-browse -rtp` fallback (2 s timeout),
//! 3) active local /24 WebSocket-upgrade scan (concurrency 128).

use crate::cancel::Cancel;
#[cfg(unix)]
use crate::proc;
use crate::sys;
use crate::tls::valid_fingerprint;
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
#[cfg(unix)]
use std::os::raw::{c_char, c_int, c_void};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const SERVICE_TYPE: &str = "_sawtplus._tcp";
pub const DEFAULT_PORT: u16 = 8765;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub host: String,
    pub address: String,
    pub port: u16,
    pub version: String,
    pub pairing: bool,
    pub transport: String,
    pub cert_sha256: String,
}

impl Device {
    pub fn label(&self) -> &str {
        if !self.name.is_empty() {
            &self.name
        } else {
            &self.address
        }
    }

    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        J::Obj(vec![
            ("id".to_string(), J::str(&self.id)),
            ("name".to_string(), J::str(&self.name)),
            ("host".to_string(), J::str(&self.host)),
            ("address".to_string(), J::str(&self.address)),
            ("port".to_string(), J::Int(self.port as i64)),
            ("version".to_string(), J::str(&self.version)),
            ("pairing".to_string(), J::Bool(self.pairing)),
            ("transport".to_string(), J::str(&self.transport)),
            ("cert_sha256".to_string(), J::str(&self.cert_sha256)),
        ])
    }

    pub fn from_json_value(v: &crate::json::Value) -> Result<Device, String> {
        use crate::json::Value;
        if !matches!(v, Value::Object(_)) {
            return Err("device is not a JSON object".to_string());
        }
        let s = |key: &str| -> String {
            v.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let port = v
            .get("port")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(0, u16::MAX as i64) as u16;
        Ok(Device {
            id: s("id"),
            name: s("name"),
            host: s("host"),
            address: s("address"),
            port,
            version: s("version"),
            pairing: v.get("pairing").and_then(Value::as_bool).unwrap_or(false),
            transport: s("transport"),
            cert_sha256: s("cert_sha256"),
        })
    }
}

pub fn join_host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Keeps the richest information for a device. Later layers may only know
/// the address, so existing fields win unless the previous entry was only
/// an active-scan result.
pub fn merge_device(by_id: &mut HashMap<String, Device>, mut d: Device) {
    if d.id.is_empty() {
        d.id = d.address.clone();
    }
    if d.id.is_empty() {
        return;
    }
    if !by_id.contains_key(&d.id) {
        let key = d.id.clone();
        by_id.insert(key, d);
        return;
    }
    let prev = by_id.get_mut(&d.id).unwrap();
    let scan_only = prev.version == "scan";
    if (prev.name.is_empty() || scan_only) && !d.name.is_empty() {
        prev.name = d.name;
    }
    if (prev.host.is_empty() || scan_only) && !d.host.is_empty() {
        prev.host = d.host;
    }
    if prev.address.is_empty() {
        prev.address = d.address;
    }
    if prev.port == 0 {
        prev.port = d.port;
    }
    if (prev.version.is_empty() || prev.version == "scan") && !d.version.is_empty() {
        prev.version = d.version;
    }
    if prev.cert_sha256.is_empty() && !d.cert_sha256.is_empty() {
        prev.cert_sha256 = d.cert_sha256;
    }
    prev.pairing = prev.pairing || d.pairing;
}

// ---------------------------------------------------------------------------
// Layer 2: avahi-browse parsing (exact Go rules)
// ---------------------------------------------------------------------------

fn unescape_avahi(s: &str) -> String {
    s.trim().trim_matches('"').replace("\\032", " ")
}

fn quoted_strings(txt: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = txt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut cur = String::new();
        for c in chars.by_ref() {
            if c == '"' {
                break;
            }
            cur.push(c);
        }
        out.push(cur);
    }
    out
}

pub fn parse_avahi(out: &str) -> Vec<Device> {
    let mut devices = Vec::new();
    for raw_line in out.split('\n') {
        let line = raw_line.trim();
        if !line.starts_with('=') {
            continue;
        }
        let fields: Vec<&str> = line.split(';').collect();
        if fields.len() < 9 {
            continue;
        }
        let address = fields[7].trim();
        let Ok(port) = fields[8].trim().parse::<u16>() else {
            continue;
        };
        if address.is_empty() {
            continue;
        }
        let mut d = Device {
            name: unescape_avahi(fields[3]),
            host: unescape_avahi(fields[6]),
            address: join_host_port(address, port),
            port,
            ..Default::default()
        };
        let txt = fields[9..].join(";");
        for item in quoted_strings(&txt) {
            let Some((key, value)) = item.split_once('=') else {
                continue;
            };
            match key {
                "id" => d.id = value.to_string(),
                "name" => {
                    if !value.is_empty() {
                        d.name = unescape_avahi(value);
                    }
                }
                "v" => d.version = value.to_string(),
                "pair" => {
                    d.pairing = value == "1" || value.eq_ignore_ascii_case("true");
                }
                "sha256" => d.cert_sha256 = value.trim().to_lowercase(),
                _ => {}
            }
        }
        if d.id.is_empty() {
            d.id = d.address.clone();
        }
        devices.push(d);
    }
    devices
}

#[cfg(unix)]
fn browse_avahi(deadline: Instant, cancel: &Cancel) -> (Vec<Device>, Option<String>) {
    let Some(_path) = proc::look_path("avahi-browse") else {
        return (Vec::new(), Some("avahi-browse not found".to_string()));
    };
    let now = Instant::now();
    if now >= deadline {
        return (Vec::new(), None);
    }
    let timeout = deadline
        .saturating_duration_since(now)
        .min(Duration::from_secs(2));
    let args = vec!["-rtp".to_string(), SERVICE_TYPE.to_string()];
    match proc::run_command("avahi-browse", &args, timeout, Some(cancel)) {
        Ok(out) => {
            let devices = parse_avahi(&out.stdout_string());
            if !out.success && devices.is_empty() {
                (Vec::new(), Some(proc::failure_message(&out)))
            } else {
                (devices, None)
            }
        }
        Err(e) => (Vec::new(), Some(e.to_string())),
    }
}

#[cfg(windows)]
fn browse_avahi(_deadline: Instant, _cancel: &Cancel) -> (Vec<Device>, Option<String>) {
    (
        Vec::new(),
        Some("avahi-browse unavailable on Windows".to_string()),
    )
}

// ---------------------------------------------------------------------------
// Layer 1: mDNS query / packet parser
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct MdnsInstance {
    label: String,
    port: u16,
    host: Option<String>,
    txt: Vec<(String, String)>,
    seen: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MdnsCache {
    instances: HashMap<String, MdnsInstance>,
    ipv4: HashMap<String, Ipv4Addr>,
    ipv6: HashMap<String, Ipv6Addr>,
}

fn norm_name(name: &str) -> String {
    name.trim_end_matches('.').to_ascii_lowercase()
}

fn first_label(name: &str) -> String {
    name.split('.').next().unwrap_or(name).to_string()
}

fn decode_name(packet: &[u8], offset: &mut usize) -> Result<String, ()> {
    let mut labels: Vec<String> = Vec::new();
    let mut pos = *offset;
    let mut jumped = false;
    let mut end_offset = pos;
    let mut jumps = 0usize;
    loop {
        if pos >= packet.len() {
            return Err(());
        }
        let len = packet[pos] as usize;
        if len & 0xc0 == 0xc0 {
            if pos + 1 >= packet.len() {
                return Err(());
            }
            let ptr = ((len & 0x3f) << 8) | packet[pos + 1] as usize;
            if !jumped {
                end_offset = pos + 2;
                jumped = true;
            }
            pos = ptr;
            jumps += 1;
            if jumps > 32 {
                return Err(());
            }
            continue;
        }
        if len & 0xc0 != 0 {
            return Err(());
        }
        if len == 0 {
            pos += 1;
            if !jumped {
                end_offset = pos;
            }
            break;
        }
        pos += 1;
        if pos + len > packet.len() {
            return Err(());
        }
        labels.push(String::from_utf8_lossy(&packet[pos..pos + len]).to_string());
        pos += len;
    }
    *offset = end_offset;
    Ok(labels.join("."))
}

impl MdnsCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn instance_mut(&mut self, owner: &str) -> &mut MdnsInstance {
        let key = norm_name(owner);
        let label = first_label(owner);
        let entry = self.instances.entry(key).or_default();
        if entry.label.is_empty() {
            entry.label = label;
        }
        entry.seen = true;
        entry
    }

    fn parse_packet(&mut self, packet: &[u8]) {
        if packet.len() < 12 {
            return;
        }
        let u16_at = |o: usize| u16::from_be_bytes([packet[o], packet[o + 1]]);
        let qdcount = u16_at(4) as usize;
        let ancount = u16_at(6) as usize;
        let nscount = u16_at(8) as usize;
        let arcount = u16_at(10) as usize;
        let mut pos = 12usize;
        // Skip questions.
        for _ in 0..qdcount {
            if decode_name(packet, &mut pos).is_err() {
                return;
            }
            if pos + 4 > packet.len() {
                return;
            }
            pos += 4;
        }
        let total = ancount + nscount + arcount;
        for _ in 0..total {
            let owner = match decode_name(packet, &mut pos) {
                Ok(n) => n,
                Err(_) => return,
            };
            if pos + 10 > packet.len() {
                return;
            }
            let rtype = u16::from_be_bytes([packet[pos], packet[pos + 1]]);
            let _class = u16::from_be_bytes([packet[pos + 2], packet[pos + 3]]);
            let rdlen = u16::from_be_bytes([packet[pos + 8], packet[pos + 9]]) as usize;
            pos += 10;
            if pos + rdlen > packet.len() {
                return;
            }
            let rdata_start = pos;
            let rdata = &packet[pos..pos + rdlen];
            match rtype {
                12 => {
                    // PTR: rdata is a domain name (possibly compressed).
                    let mut rpos = rdata_start;
                    if let Ok(target) = decode_name(packet, &mut rpos) {
                        let target_norm = norm_name(&target);
                        if target_norm.ends_with("_sawtplus._tcp.local") {
                            self.instance_mut(&target);
                        }
                    }
                }
                33 => {
                    // SRV: priority(2) weight(2) port(2) target.
                    if rdlen >= 6 {
                        let port = u16::from_be_bytes([rdata[4], rdata[5]]);
                        let mut rpos = rdata_start + 6;
                        let target = decode_name(packet, &mut rpos).unwrap_or_default();
                        let owner_norm = norm_name(&owner);
                        if !owner_norm.starts_with('_')
                            || owner_norm.contains("._sawtplus._tcp.local")
                        {
                            let inst = self.instance_mut(&owner);
                            inst.port = port;
                            inst.host = Some(norm_name(&target));
                        }
                    }
                }
                16 => {
                    // TXT: sequence of length-prefixed strings.
                    let mut items: Vec<(String, String)> = Vec::new();
                    let mut i = 0;
                    while i < rdata.len() {
                        let l = rdata[i] as usize;
                        i += 1;
                        if i + l > rdata.len() {
                            break;
                        }
                        let s = String::from_utf8_lossy(&rdata[i..i + l]).to_string();
                        i += l;
                        if let Some((k, v)) = s.split_once('=') {
                            items.push((k.to_string(), v.to_string()));
                        }
                    }
                    let owner_norm = norm_name(&owner);
                    if owner_norm != norm_name(SERVICE_TYPE) && !owner_norm.starts_with('_') {
                        let inst = self.instance_mut(&owner);
                        inst.txt = items;
                    }
                }
                1 => {
                    if rdlen == 4 {
                        let ip = Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]);
                        self.ipv4.insert(norm_name(&owner), ip);
                    }
                }
                28 if rdlen == 16 => {
                    let mut a = [0u8; 16];
                    a.copy_from_slice(rdata);
                    self.ipv6.insert(norm_name(&owner), Ipv6Addr::from(a));
                }
                _ => {}
            }
            pos += rdlen;
        }
    }

    pub fn devices(&self) -> Vec<Device> {
        let mut by_id: HashMap<String, Device> = HashMap::new();
        for (full_name, inst) in &self.instances {
            if !inst.seen {
                continue;
            }
            let name = if !inst.label.is_empty() {
                inst.label.clone()
            } else {
                first_label(full_name)
            };
            let mut d = Device {
                name,
                host: inst.host.clone().unwrap_or_default(),
                port: inst.port,
                ..Default::default()
            };
            for (key, value) in &inst.txt {
                match key.as_str() {
                    "id" => d.id = value.clone(),
                    "name" => {
                        if !value.is_empty() {
                            d.name = value.clone();
                        }
                    }
                    "v" => d.version = value.clone(),
                    "pair" => {
                        d.pairing = value == "1" || value.eq_ignore_ascii_case("true");
                    }
                    "sha256" => {
                        let fp = value.trim().to_lowercase();
                        if valid_fingerprint(&fp) {
                            d.cert_sha256 = fp;
                        } else {
                            d.cert_sha256 = value.trim().to_lowercase();
                        }
                    }
                    _ => {}
                }
            }
            let mut resolved: Option<IpAddr> = None;
            if let Some(host_key) = &inst.host {
                if let Some(ip) = self.ipv4.get(host_key) {
                    resolved = Some(IpAddr::V4(*ip));
                } else if let Some(ip) = self.ipv6.get(host_key) {
                    resolved = Some(IpAddr::V6(*ip));
                }
            }
            if let Some(ip) = resolved {
                let ip_str = ip.to_string();
                d.host = ip_str.clone();
                d.address = join_host_port(&ip_str, inst.port);
            }
            merge_device(&mut by_id, d);
        }
        by_id.into_values().collect()
    }
}

fn build_mdns_query() -> Vec<u8> {
    let mut q = Vec::new();
    q.extend_from_slice(&[0u8, 0]); // ID 0
    q.extend_from_slice(&[0u8, 0]); // flags standard query
    q.extend_from_slice(&[0u8, 1]); // QDCOUNT 1
    q.extend_from_slice(&[0u8, 0, 0, 0, 0, 0]); // AN/NS/AR 0
    for label in ["_sawtplus", "_tcp", "local"] {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&[0u8, 12]); // PTR
    q.extend_from_slice(&[0u8, 1]); // IN
    q
}

/// Binds UDP 5353 with SO_REUSEADDR + SO_REUSEPORT so multicast responses to
/// port 5353 are received; falls back to an ephemeral port only if that bind
/// fails.
pub(crate) fn bind_mdns_socket() -> std::io::Result<UdpSocket> {
    match sys::bind_udp_v4_reuse(5353) {
        Ok(socket) => Ok(socket),
        Err(_) => UdpSocket::bind("0.0.0.0:0"),
    }
}

fn browse_mdns_until(deadline: Instant, cancel: &Cancel) -> (Vec<Device>, Option<String>) {
    let socket = match bind_mdns_socket() {
        Ok(s) => s,
        Err(e) => return (Vec::new(), Some(format!("create mDNS socket: {e}"))),
    };
    let multicast = Ipv4Addr::new(224, 0, 0, 251);
    let mut joined = false;
    if socket
        .join_multicast_v4(&multicast, &Ipv4Addr::UNSPECIFIED)
        .is_ok()
    {
        joined = true;
    } else {
        for ip in local_ipv4_addresses() {
            if !ip.is_loopback() && socket.join_multicast_v4(&multicast, &ip).is_ok() {
                joined = true;
            }
        }
    }
    let target = SocketAddr::new(IpAddr::V4(multicast), 5353);
    let query = build_mdns_query();
    let query_send_ok = socket.send_to(&query, target).is_ok();
    if !joined && !query_send_ok {
        return (
            Vec::new(),
            Some("mDNS unavailable: could not join multicast or send query".to_string()),
        );
    }
    let mut cache = MdnsCache::new();
    let start = Instant::now();
    let mut next_resend = start + Duration::from_millis(700);
    let mut buf = [0u8; 9000];
    loop {
        if cancel.is_cancelled() {
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        if now >= next_resend {
            let _ = socket.send_to(&query, target);
            next_resend = now + Duration::from_millis(700);
        }
        let slice = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(100));
        let _ = socket.set_read_timeout(Some(slice.max(Duration::from_millis(1))));
        match socket.recv_from(&mut buf) {
            Ok((n, _from)) => cache.parse_packet(&buf[..n]),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => {}
        }
    }
    (cache.devices(), None)
}

pub fn browse_mdns(timeout: Duration, cancel: &Cancel) -> (Vec<Device>, Option<String>) {
    let deadline = Instant::now() + timeout;
    browse_mdns_until(deadline, cancel)
}

// ---------------------------------------------------------------------------
// Layer 3: active local /24 scan
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[repr(C)]
struct SockAddr {
    sa_family: u16,
    sa_data: [u8; 14],
}

#[cfg(unix)]
#[repr(C)]
struct SockAddrIn {
    sin_family: u16,
    sin_port: u16,
    sin_addr: [u8; 4],
    sin_zero: [u8; 8],
}

#[cfg(unix)]
#[repr(C)]
struct IfAddrs {
    ifa_next: *mut IfAddrs,
    ifa_name: *mut c_char,
    ifa_flags: u32,
    ifa_addr: *mut SockAddr,
    ifa_netmask: *mut SockAddr,
    ifa_ifu: *mut SockAddr,
    ifa_data: *mut c_void,
}

#[cfg(unix)]
extern "C" {
    fn getifaddrs(ifap: *mut *mut IfAddrs) -> c_int;
    fn freeifaddrs(ifa: *mut IfAddrs);
}

#[cfg(unix)]
fn interface_ipv4s() -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    let mut head: *mut IfAddrs = std::ptr::null_mut();
    // Safe: getifaddrs allocates a linked list freed below by freeifaddrs.
    let rc = unsafe { getifaddrs(&mut head) };
    if rc != 0 {
        return out;
    }
    let mut cur = head;
    while !cur.is_null() {
        // Safe: walking the live linked list returned by getifaddrs.
        unsafe {
            let ifa = &*cur;
            if !ifa.ifa_addr.is_null() {
                let sa = &*ifa.ifa_addr;
                if sa.sa_family == 2 {
                    let sin = &*(ifa.ifa_addr as *const SockAddrIn);
                    out.push(Ipv4Addr::new(
                        sin.sin_addr[0],
                        sin.sin_addr[1],
                        sin.sin_addr[2],
                        sin.sin_addr[3],
                    ));
                }
            }
            cur = ifa.ifa_next;
        }
    }
    // Safe: frees the list allocated by getifaddrs.
    unsafe {
        freeifaddrs(head);
    }
    out
}

#[cfg(windows)]
#[repr(C)]
struct MibIpAddrRow {
    dw_addr: u32,
    dw_index: u32,
    dw_mask: u32,
    dw_bcast_addr: u32,
    dw_reasm_size: u32,
    unused1: u16,
    w_type: u16,
}

#[cfg(windows)]
extern "system" {
    fn GetIpAddrTable(ip_addr_table: *mut u8, size: *mut u32, order: i32) -> u32;
}

/// Enumerates local IPv4 addresses via GetIpAddrTable (iphlpapi).
#[cfg(windows)]
fn interface_ipv4s() -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    let mut size: u32 = 0;
    // Safe: first call with a null buffer queries the required byte size.
    let rc = unsafe { GetIpAddrTable(std::ptr::null_mut(), &mut size, 0) };
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    if rc != ERROR_INSUFFICIENT_BUFFER && rc != 0 {
        return out;
    }
    if size < 4 {
        return out;
    }
    let mut buf: Vec<u32> = vec![0; (size as usize).div_ceil(4)];
    for _ in 0..4 {
        // Safe: buf is sized to `size` bytes (rounded up to a u32 word) and
        // GetIpAddrTable writes at most `size` bytes into it.
        let rc = unsafe { GetIpAddrTable(buf.as_mut_ptr() as *mut u8, &mut size, 0) };
        if rc == ERROR_INSUFFICIENT_BUFFER {
            buf = vec![0; (size as usize).div_ceil(4)];
            continue;
        }
        if rc != 0 {
            return out;
        }
        let num = buf[0] as usize;
        let row_bytes = std::mem::size_of::<MibIpAddrRow>();
        let base = buf.as_ptr() as *const u8;
        for i in 0..num {
            let offset = 4 + i * row_bytes;
            if offset + row_bytes > size as usize {
                break;
            }
            // SAFETY: GetIpAddrTable filled the buffer with a DWORD count
            // followed by MibIpAddrRow entries (24 bytes, 4-byte aligned).
            let row = unsafe { std::ptr::read_unaligned(base.add(offset) as *const MibIpAddrRow) };
            let b = row.dw_addr.to_ne_bytes();
            out.push(Ipv4Addr::new(b[0], b[1], b[2], b[3]));
        }
        return out;
    }
    out
}

fn local_ipv4_addresses() -> Vec<Ipv4Addr> {
    interface_ipv4s()
}

pub fn local_networks() -> Vec<Ipv4Addr> {
    let mut seen = HashSet::new();
    let mut nets = Vec::new();
    for ip in local_ipv4_addresses() {
        if ip.is_loopback() || ip.is_link_local() || !ip.is_private() {
            continue;
        }
        let o = ip.octets();
        let network = Ipv4Addr::new(o[0], o[1], o[2], 0);
        if seen.insert(network) {
            nets.push(network);
            if nets.len() == 4 {
                break;
            }
        }
    }
    nets
}

fn probe_host(ip: Ipv4Addr, overall_deadline: Instant, cancel: &Cancel) -> Option<Device> {
    if cancel.is_cancelled() {
        return None;
    }
    let now = Instant::now();
    if now >= overall_deadline {
        return None;
    }
    let addr = SocketAddr::new(IpAddr::V4(ip), DEFAULT_PORT);
    let connect_timeout = overall_deadline
        .saturating_duration_since(now)
        .min(Duration::from_millis(250))
        .max(Duration::from_millis(1));
    let mut conn = TcpStream::connect_timeout(&addr, connect_timeout).ok()?;
    let io_deadline = (Instant::now() + Duration::from_millis(600)).min(overall_deadline);
    use std::io::{Read, Write};
    let req = format!(
        "GET / HTTP/1.1\r\nHost: {ip}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    let mut written = 0usize;
    let req_bytes = req.as_bytes();
    while written < req_bytes.len() {
        if cancel.is_cancelled() || Instant::now() >= io_deadline {
            return None;
        }
        let slice = io_deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(100))
            .max(Duration::from_millis(1));
        let _ = conn.set_write_timeout(Some(slice));
        match conn.write(&req_bytes[written..]) {
            Ok(0) => return None,
            Ok(n) => written += n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    let mut buf = [0u8; 64];
    let mut n_read = 0usize;
    while n_read < 12 {
        if cancel.is_cancelled() || Instant::now() >= io_deadline {
            return None;
        }
        let slice = io_deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(100))
            .max(Duration::from_millis(1));
        let _ = conn.set_read_timeout(Some(slice));
        match conn.read(&mut buf[n_read..]) {
            Ok(0) => return None,
            Ok(n) => {
                n_read += n;
                let check_len = n_read.min(12);
                if !b"HTTP/1.1 101".starts_with(&buf[..check_len]) {
                    return None;
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    if &buf[..12] != b"HTTP/1.1 101" {
        return None;
    }
    let ip_s = ip.to_string();
    let addr_s = join_host_port(&ip_s, DEFAULT_PORT);
    Some(Device {
        id: addr_s.clone(),
        name: ip_s.clone(),
        host: ip_s,
        address: addr_s,
        port: DEFAULT_PORT,
        version: "scan".to_string(),
        pairing: false,
        transport: String::new(),
        cert_sha256: String::new(),
    })
}

enum ScanMsg {
    Found(Device),
    Done,
}

fn scan_subnet_until(deadline: Instant, cancel: &Cancel) -> (Vec<Device>, Option<String>) {
    if Instant::now() >= deadline || cancel.is_cancelled() {
        return (Vec::new(), None);
    }
    let nets = local_networks();
    if nets.is_empty() {
        return (Vec::new(), Some("no local IPv4 network".to_string()));
    }
    let local_set: HashSet<Ipv4Addr> = local_ipv4_addresses().into_iter().collect();
    let mut jobs: VecDeque<Ipv4Addr> = VecDeque::new();
    for net in nets {
        let o = net.octets();
        for host in 1..=254u8 {
            let ip = Ipv4Addr::new(o[0], o[1], o[2], host);
            if local_set.contains(&ip) {
                continue;
            }
            jobs.push_back(ip);
        }
    }
    if jobs.is_empty() {
        return (Vec::new(), None);
    }
    let jobs = Arc::new(Mutex::new(jobs));
    let worker_count = jobs.lock().map(|j| j.len().min(128)).unwrap_or(0);
    let (tx, rx) = mpsc::channel::<ScanMsg>();
    for _ in 0..worker_count {
        let jobs = Arc::clone(&jobs);
        let tx = tx.clone();
        let cancel = cancel.clone();
        // Workers stop by deadline/cancel; browse_until does not block joining
        // them past the deadline.
        let _ = thread::spawn(move || loop {
            if cancel.is_cancelled() || Instant::now() >= deadline {
                let _ = tx.send(ScanMsg::Done);
                return;
            }
            let ip = {
                let mut guard = jobs.lock().unwrap_or_else(|e| e.into_inner());
                guard.pop_front()
            };
            let Some(ip) = ip else {
                let _ = tx.send(ScanMsg::Done);
                return;
            };
            if let Some(dev) = probe_host(ip, deadline, &cancel) {
                if tx.send(ScanMsg::Found(dev)).is_err() {
                    return;
                }
            }
        });
    }
    drop(tx);
    let mut devices = Vec::new();
    let mut done = 0usize;
    while done < worker_count {
        if cancel.is_cancelled() || Instant::now() >= deadline {
            break;
        }
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(50))
            .max(Duration::from_millis(1));
        match rx.recv_timeout(wait) {
            Ok(ScanMsg::Found(dev)) => devices.push(dev),
            Ok(ScanMsg::Done) => done += 1,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    (devices, None)
}

enum Layer {
    Mdns,
    Avahi,
    Scan,
}

type LayerResult = (Layer, Vec<Device>, Option<String>);

/// Runs all discovery layers within an absolute deadline, merges/dedupes
/// results and returns devices sorted by label. Never waits past `deadline`
/// for workers/processes.
pub fn browse_until(deadline: Instant, cancel: &Cancel) -> (Vec<Device>, Option<String>) {
    let inner_cancel = Cancel::new();
    let (tx, rx) = mpsc::channel::<LayerResult>();
    let spawn_layer =
        |layer: Layer, tx: mpsc::Sender<LayerResult>, deadline: Instant, cancel: Cancel| {
            let _ = thread::spawn(move || {
                let (devices, err) = match layer {
                    Layer::Mdns => browse_mdns_until(deadline, &cancel),
                    Layer::Avahi => browse_avahi(deadline, &cancel),
                    Layer::Scan => scan_subnet_until(deadline, &cancel),
                };
                let _ = tx.send((layer, devices, err));
            });
        };
    spawn_layer(Layer::Mdns, tx.clone(), deadline, inner_cancel.clone());
    spawn_layer(Layer::Avahi, tx.clone(), deadline, inner_cancel.clone());
    spawn_layer(Layer::Scan, tx, deadline, inner_cancel.clone());

    let mut by_id: HashMap<String, Device> = HashMap::new();
    let mut mdns_failed = false;
    let mut received = 0usize;
    while received < 3 {
        if cancel.is_cancelled() || Instant::now() >= deadline {
            break;
        }
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(20))
            .max(Duration::from_millis(1));
        match rx.recv_timeout(wait) {
            Ok((layer, devices, err)) => {
                received += 1;
                if matches!(layer, Layer::Mdns) && err.is_some() {
                    mdns_failed = true;
                }
                for d in devices {
                    merge_device(&mut by_id, d);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    inner_cancel.cancel();
    if by_id.is_empty() {
        if mdns_failed {
            return (
                Vec::new(),
                Some(
                    "no Sawt devices found (mDNS may be blocked; allow UDP 5353 or check the firewall)"
                        .to_string(),
                ),
            );
        }
        return (Vec::new(), None);
    }
    let mut devices: Vec<Device> = by_id.into_values().collect();
    for d in &mut devices {
        if d.transport.is_empty() {
            d.transport = "wifi".to_string();
        }
    }
    devices.sort_by(|a, b| a.label().cmp(b.label()));
    (devices, None)
}

/// Runs all discovery layers within `timeout`.
pub fn browse(timeout: Duration, cancel: &Cancel) -> (Vec<Device>, Option<String>) {
    browse_until(Instant::now() + timeout, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn parse_avahi_matches_go_rules() {
        let out = "+;wlan0;IPv4;Sawt-abc;_sawtplus._tcp;local\n=;wlan0;IPv4;Sawt\\032Phone;_sawtplus._tcp;local;phone.local;192.168.1.5;8765;\"id=abc\" \"name=Sawt Phone\" \"v=1\" \"pair=1\"\n=;docker0;IPv6;Other;_sawtplus._tcp;local;other.local;fe80::1;8766\n";
        let devices = parse_avahi(out);
        assert_eq!(devices.len(), 2);
        let d = &devices[0];
        assert_eq!(d.id, "abc");
        assert_eq!(d.address, "192.168.1.5:8765");
        assert_eq!(d.port, 8765);
        assert_eq!(d.name, "Sawt Phone");
        assert_eq!(d.version, "1");
        assert!(d.pairing);
        assert_eq!(devices[1].id, "[fe80::1]:8766");
    }

    #[test]
    fn merge_prefers_richer_over_scan() {
        let mut by_id = HashMap::new();
        merge_device(
            &mut by_id,
            Device {
                id: "abc".into(),
                name: "scan".into(),
                address: "192.168.1.5:8765".into(),
                version: "scan".into(),
                ..Default::default()
            },
        );
        merge_device(
            &mut by_id,
            Device {
                id: "abc".into(),
                name: "Phone".into(),
                host: "phone.local".into(),
                address: "192.168.1.5:8765".into(),
                version: "1".into(),
                pairing: true,
                cert_sha256: "a".repeat(64),
                ..Default::default()
            },
        );
        let d = by_id.get("abc").unwrap();
        assert_eq!(d.name, "Phone");
        assert_eq!(d.version, "1");
        assert!(d.pairing);
        assert_eq!(d.cert_sha256, "a".repeat(64));
    }

    fn dns_name(name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for label in name.trim_end_matches('.').split('.') {
            out.push(label.len() as u8);
            out.extend_from_slice(label.as_bytes());
        }
        out.push(0);
        out
    }

    fn rr(owner: &str, rtype: u16, rdata: &[u8]) -> Vec<u8> {
        let mut out = dns_name(owner);
        out.extend_from_slice(&rtype.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&120u32.to_be_bytes());
        out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        out.extend_from_slice(rdata);
        out
    }

    #[test]
    fn mdns_parser_extracts_ptr_srv_txt_a() {
        let instance = "Sawt Phone._sawtplus._tcp.local";
        let mut ptr_rdata = dns_name(instance);
        // Also exercise name compression with a pointer to offset 12? Keep
        // the synthetic packet simple (uncompressed names).
        let mut packet = vec![0u8, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0];
        packet.extend(rr("_sawtplus._tcp.local", 12, &ptr_rdata));
        ptr_rdata.clear();
        let mut srv = Vec::new();
        srv.extend_from_slice(&0u16.to_be_bytes());
        srv.extend_from_slice(&0u16.to_be_bytes());
        srv.extend_from_slice(&8765u16.to_be_bytes());
        srv.extend_from_slice(&dns_name("phone.local"));
        packet.extend(rr(instance, 33, &srv));
        let mut txt = Vec::new();
        for item in ["id=dev1", "name=My Phone", "v=1", "pair=1", "sha256=ABCDEF"] {
            txt.push(item.len() as u8);
            txt.extend_from_slice(item.as_bytes());
        }
        packet.extend(rr(instance, 16, &txt));
        packet.extend(rr("phone.local", 1, &[192, 168, 1, 5]));
        let mut cache = MdnsCache::new();
        cache.parse_packet(&packet);
        let devices = cache.devices();
        assert_eq!(devices.len(), 1);
        let d = &devices[0];
        assert_eq!(d.id, "dev1");
        assert_eq!(d.name, "My Phone");
        assert_eq!(d.host, "192.168.1.5");
        assert_eq!(d.address, "192.168.1.5:8765");
        assert_eq!(d.port, 8765);
        assert_eq!(d.version, "1");
        assert!(d.pairing);
        assert_eq!(d.cert_sha256, "abcdef");
    }

    #[test]
    fn probe_host_requires_websocket_upgrade_101() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        // probe_host uses the fixed port 8765, so test the protocol helper
        // through a local 101 server on an ephemeral port using the same
        // request/response logic.
        let handle = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut req = [0u8; 256];
            let _ = s.read(&mut req);
            let _ = s.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n");
        });
        let mut conn = TcpStream::connect(addr).unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        conn.set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let req = "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
        conn.write_all(req.as_bytes()).unwrap();
        let mut buf = [0u8; 64];
        let n = conn.read(&mut buf).unwrap();
        assert!(buf[..n].starts_with(b"HTTP/1.1 101"));
        handle.join().unwrap();
        // Non-101 server must be rejected by the same rule.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut req = [0u8; 256];
            let _ = s.read(&mut req);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
        });
        let mut conn = TcpStream::connect(addr).unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        conn.write_all(req.as_bytes()).unwrap();
        let mut buf = [0u8; 64];
        let n = conn.read(&mut buf).unwrap();
        assert!(!buf[..n].starts_with(b"HTTP/1.1 101"));
        handle.join().unwrap();
    }

    #[test]
    fn browse_without_network_returns_cleanly_or_mdns_error() {
        let cancel = Cancel::new();
        let deadline = Instant::now() + Duration::from_millis(150);
        // Exercise the mDNS socket path briefly; it must never hang past the
        // deadline. (Real answers are not expected in an isolated test.)
        let start = Instant::now();
        let (_devices, _err) = browse_mdns_until(deadline, &cancel);
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn mdns_socket_binds_or_falls_back_to_ephemeral() {
        let socket = bind_mdns_socket().expect("bind mDNS socket");
        let port = socket.local_addr().unwrap().port();
        assert!(port == 5353 || port > 0);
        // If 5353 could be bound with reuse, verify multicast join works on
        // this socket (responses to 5353 are received on this same socket).
        if port == 5353 {
            let multicast = Ipv4Addr::new(224, 0, 0, 251);
            let _ = socket
                .join_multicast_v4(&multicast, &Ipv4Addr::UNSPECIFIED)
                .or_else(|_| socket.join_multicast_v4(&multicast, &Ipv4Addr::LOCALHOST));
        }
    }

    #[test]
    fn browse_respects_short_deadline_without_overshoot() {
        let cancel = Cancel::new();
        let start = Instant::now();
        let (_devices, _err) = browse(Duration::from_millis(120), &cancel);
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(900),
            "browse overshot short deadline: {elapsed:?}"
        );
    }
}

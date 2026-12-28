use super::*;
use anyhow::Context;
use rayon::prelude::*;
use smb_rpc::interface::ShareKind;
use std::{
    collections::HashSet,
    io,
    sync::{Mutex, OnceLock},
};

use crate::i18n as lang;
use ::smb::{
    Client, ClientConfig, CreateOptions, FileAccessMask, FileAttributes, FileCreateArgs,
    FileDirectoryInformation, FileRenameInformation, Resource, UncPath,
};

struct Server {
    user: String,
    password: String,
    names: Vec<String>,
    connected: Mutex<HashSet<String>>,
}

// Each outstanding read consumes at most one SMB2 credit. Let the negotiated
// credit window limit concurrency, including on servers that grant one credit.
const CREDIT: usize = 64 * 1024;
const PIPELINE: usize = 8;

fn read_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(PIPELINE)
            .thread_name(|i| format!("smb-read-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

struct OpenFile(::smb::File);
impl Drop for OpenFile {
    fn drop(&mut self) {
        let _ = self.0.close();
    }
}
pub(crate) struct SmbReader {
    file: Arc<OpenFile>,
    offset: u64,
    parallel: bool,
}
impl SmbReader {
    pub(super) fn at(&self, offset: u64) -> Self {
        Self {
            file: self.file.clone(),
            offset,
            parallel: self.parallel,
        }
    }
}
impl Read for SmbReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // smb 0.13's Seek does not move its cursor. Use independent offsets
        // even when a player and Windows read different parts of one file.
        let file = &self.file.0;
        let len = buf.len().min(CREDIT * PIPELINE);
        if self.parallel
            && len > CREDIT
            && let Some(pool) = read_pool()
        {
            let start = self.offset;
            pool.install(|| {
                buf[..len].par_chunks_mut(CREDIT).enumerate().try_for_each(
                    |(i, mut part)| -> io::Result<()> {
                        let mut at = start + (i * CREDIT) as u64;
                        while !part.is_empty() {
                            let n = file.read_block(part, at, None, false)?;
                            if n == 0 {
                                return Err(io::ErrorKind::UnexpectedEof.into());
                            }
                            at += n as u64;
                            part = &mut part[n..];
                        }
                        Ok(())
                    },
                )
            })?;
            self.offset += len as u64;
            return Ok(len);
        }
        let n = file.read_block(&mut buf[..len.min(CREDIT)], self.offset, None, false)?;
        self.offset += n as u64;
        Ok(n)
    }
}

pub struct Smb {
    client: Client,
    parallel: bool,
    share: UncPath,
    prefix: String,
    server: Option<Server>,
}
impl Smb {
    pub fn new(p: &Profile) -> Result<Self> {
        let mut config = ClientConfig::default();
        config.connection.port = Some(p.port);
        config.connection.smb2_only_negotiate = true;
        config.dfs = false;
        let client = Client::new(config);
        let (name, prefix) = p
            .path
            .trim_matches('/')
            .split_once('/')
            .unwrap_or((p.path.trim_matches('/'), ""));
        let share =
            UncPath::new(&p.host)?.with_share(if name.is_empty() { "IPC$" } else { name })?;
        let user = if p.domain.is_empty() {
            p.user.clone()
        } else {
            format!(r"{}\{}", p.domain, p.user)
        };
        client.share_connect(&share, &user, p.password.clone())?;
        let parallel = client
            .get_connection(&p.host)?
            .conn_info()
            .is_some_and(|c| c.negotiation.caps.large_mtu());
        let server = if name.is_empty() {
            let names: Vec<_> = client
                .list_shares(&p.host)
                .context(lang::smb_list_failed())?
                .into_iter()
                .filter(|s| s.share_type.kind() == ShareKind::Disk && !s.share_type.special())
                .filter_map(|s| {
                    s.netname
                        .as_ref()
                        .map(|n| n.to_string().trim_end_matches('\0').to_owned())
                })
                .filter(|n| !n.ends_with('$') && validate_name(n).is_ok())
                .collect();
            ensure!(!names.is_empty(), lang::smb_list_failed());
            Some(Server {
                user,
                password: p.password.clone(),
                names,
                connected: Mutex::default(),
            })
        } else {
            None
        };
        Ok(Self {
            server,
            parallel,
            client,
            share,
            prefix: prefix.to_owned(),
        })
    }
    fn resolve(&self, path: &str, allow_root: bool) -> Result<(UncPath, String)> {
        let Some(server) = &self.server else {
            let name = format!("{}/{path}", self.prefix)
                .trim_matches('/')
                .replace('/', r"\");
            return Ok((self.share.clone(), name));
        };
        let (name, rest) = path.split_once('/').unwrap_or((path, ""));
        ensure!(
            (allow_root || !rest.is_empty()) && server.names.iter().any(|n| n == name),
            lang::smb_root_locked()
        );
        let share = UncPath::new(self.share.server())?.with_share(name)?;
        let mut connected = server.connected.lock().unwrap();
        if !connected.contains(name) {
            self.client
                .share_connect(&share, &server.user, server.password.clone())?;
            connected.insert(name.to_owned());
        }
        Ok((share, rest.replace('/', r"\")))
    }
    fn open(&self, path: &str, args: FileCreateArgs) -> Result<Resource> {
        let (share, name) = self.resolve(path, false)?;
        Ok(self.client.create_file(&share.with_path(&name), &args)?)
    }
}
impl Remote for Smb {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        if path.is_empty()
            && let Some(server) = &self.server
        {
            return Ok(server
                .names
                .iter()
                .map(|n| Entry {
                    name: n.clone(),
                    dir: true,
                    size: 0,
                })
                .collect());
        }
        let (share, name) = self.resolve(path, true)?;
        let resource = self
            .client
            .create_file(&share.with_path(&name), &FileCreateArgs::make_list_dir())?;
        let dir = resource
            .as_dir()
            .ok_or_else(|| anyhow::anyhow!(lang::not_dir()))?;
        let mut items = vec![];
        for item in dir.query::<FileDirectoryInformation>("*")? {
            let item = item?;
            let name = item.file_name.to_string();
            if !matches!(name.as_str(), "." | "..") {
                items.push(Entry {
                    name,
                    dir: item.file_attributes.directory(),
                    size: item.end_of_file,
                });
            }
        }
        dir.close()?;
        Ok(items)
    }
    fn reader(&self, path: &str, offset: u64, _: u64) -> Result<Stream> {
        let resource = self.open(
            path,
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true)),
        )?;
        ensure!(resource.is_file(), lang::not_file());
        Ok(Stream::Smb(SmbReader {
            file: Arc::new(OpenFile(resource.unwrap_file())),
            parallel: self.parallel,
            offset,
        }))
    }
    fn put(&self, path: &str, mut file: File) -> Result<()> {
        let resource = self.open(
            path,
            FileCreateArgs::make_overwrite(
                FileAttributes::new(),
                CreateOptions::new().with_non_directory_file(true),
            ),
        )?;
        ensure!(resource.is_file(), lang::not_file());
        let mut remote = resource.unwrap_file();
        std::io::copy(&mut file, &mut remote)?;
        remote.close()?;
        Ok(())
    }
    fn mkdir(&self, path: &str) -> Result<()> {
        let dir = self.open(
            path,
            FileCreateArgs::make_create_new(
                FileAttributes::new().with_directory(true),
                CreateOptions::new().with_directory_file(true),
            ),
        )?;
        dir.unwrap_dir().close()?;
        Ok(())
    }
    fn delete(&self, path: &str, _: bool) -> Result<()> {
        let item = self.open(
            path,
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_delete(true)),
        )?;
        handle(&item)?.mark_for_deletion()?;
        handle(&item)?.close()?;
        Ok(())
    }
    fn rename(&self, path: &str, to: &str) -> Result<()> {
        ensure!(
            self.server.is_none() || path.split('/').next() == to.split('/').next(),
            lang::smb_root_locked()
        );
        let (_, target) = self.resolve(to, false)?;
        let item = self.open(
            path,
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_delete(true)),
        )?;
        handle(&item)?.set_info(FileRenameInformation {
            replace_if_exists: false.into(),
            root_directory: 0,
            file_name: target.as_str().into(),
        })?;
        handle(&item)?.close()?;
        Ok(())
    }
}

fn handle(resource: &Resource) -> Result<&::smb::ResourceHandle> {
    match resource {
        Resource::Directory(d) => Ok(d.handle()),
        Resource::File(f) => Ok(f.handle()),
        _ => anyhow::bail!(lang::disk_share()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub host: String,
    pub port: u16,
}

const MDNS_ADDR: &str = "224.0.0.251:5353";
const SMB_SERVICE: &str = "_smb._tcp.local";
const MAX_SUBNETS: usize = 2;

fn build_mdns_ptr_query(name: &str) -> Vec<u8> {
    let mut pkt = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.').filter(|s| !s.is_empty()) {
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    pkt.extend_from_slice(&[0, 12, 0, 1]); // PTR, IN
    pkt
}

fn read_dns_name(buf: &[u8], mut offset: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut next_offset = None;
    let mut jumps = 0;
    loop {
        let len = *buf.get(offset)? as usize;
        if len == 0 {
            return Some((labels.join("."), next_offset.unwrap_or(offset + 1)));
        }
        if len & 0xC0 == 0xC0 {
            let b2 = *buf.get(offset + 1)? as usize;
            let ptr = ((len & 0x3F) << 8) | b2;
            if next_offset.is_none() {
                next_offset = Some(offset + 2);
            }
            jumps += 1;
            if jumps > 16 || ptr >= buf.len() {
                return None;
            }
            offset = ptr;
            continue;
        }
        offset += 1;
        let end = offset.checked_add(len)?;
        let label = std::str::from_utf8(buf.get(offset..end)?).ok()?;
        labels.push(label.to_owned());
        offset = end;
    }
}

fn parse_mdns_smb_response(
    buf: &[u8],
    instances: &mut std::collections::HashMap<String, String>,
    srv: &mut std::collections::HashMap<String, (String, u16)>,
    addrs: &mut std::collections::HashMap<String, std::net::Ipv4Addr>,
) {
    if buf.len() < 12 {
        return;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    let nscount = u16::from_be_bytes([buf[8], buf[9]]) as usize;
    let arcount = u16::from_be_bytes([buf[10], buf[11]]) as usize;
    let mut pos = 12;
    for _ in 0..qdcount {
        let Some((_, next)) = read_dns_name(buf, pos) else {
            return;
        };
        pos = next + 4;
        if pos > buf.len() {
            return;
        }
    }
    for _ in 0..ancount.saturating_add(nscount).saturating_add(arcount) {
        let Some((name, next)) = read_dns_name(buf, pos) else {
            return;
        };
        if next + 10 > buf.len() {
            return;
        }
        let rtype = u16::from_be_bytes([buf[next], buf[next + 1]]);
        let rdlen = u16::from_be_bytes([buf[next + 8], buf[next + 9]]) as usize;
        let rdata = next + 10;
        let rend = rdata + rdlen;
        if rend > buf.len() {
            return;
        }
        match rtype {
            12 if name.eq_ignore_ascii_case(SMB_SERVICE) => {
                if let Some((inst, _)) = read_dns_name(buf, rdata)
                    && let Some(friendly) = inst
                        .strip_suffix("._smb._tcp.local")
                        .or_else(|| inst.strip_suffix("._SMB._TCP.LOCAL"))
                {
                    instances.insert(inst.to_ascii_lowercase(), friendly.to_owned());
                }
            }
            33 if rdlen >= 7 => {
                let port = u16::from_be_bytes([buf[rdata + 4], buf[rdata + 5]]);
                if let Some((target, _)) = read_dns_name(buf, rdata + 6) {
                    srv.insert(name.to_ascii_lowercase(), (target.to_ascii_lowercase(), port));
                }
            }
            1 if rdlen == 4 => {
                let ip = std::net::Ipv4Addr::new(
                    buf[rdata],
                    buf[rdata + 1],
                    buf[rdata + 2],
                    buf[rdata + 3],
                );
                addrs.insert(name.to_ascii_lowercase(), ip);
            }
            _ => {}
        }
        pos = rend;
    }
}

fn build_nbstat_query() -> [u8; 50] {
    let mut pkt = [0u8; 50];
    pkt[0..2].copy_from_slice(&[0x13, 0x37]);
    pkt[4..6].copy_from_slice(&[0, 1]); // QDCOUNT = 1
    pkt[12] = 32;
    // Encoded wildcard "*" + 15 spaces in NetBIOS first-level encoding.
    pkt[13] = b'C';
    pkt[14] = b'K';
    for i in 1..16 {
        pkt[13 + i * 2] = b'A';
        pkt[14 + i * 2] = b'A';
    }
    pkt[45] = 0;
    pkt[46..48].copy_from_slice(&[0, 33]); // NBSTAT
    pkt[48..50].copy_from_slice(&[0, 1]); // IN
    pkt
}

fn parse_nbstat_name(buf: &[u8]) -> Option<String> {
    if buf.len() < 57 {
        return None;
    }
    let count = buf[56] as usize;
    let mut pos = 57;
    for _ in 0..count {
        if pos + 18 > buf.len() {
            break;
        }
        let suffix = buf[pos + 15];
        let flags = u16::from_be_bytes([buf[pos + 16], buf[pos + 17]]);
        // Unique (non-group) Workstation/File-Server service name (0x00 or 0x20).
        if flags & 0x8000 == 0 && matches!(suffix, 0x00 | 0x20) {
            let raw = std::str::from_utf8(&buf[pos..pos + 15]).ok()?;
            let trimmed = raw.trim();
            if !trimmed.is_empty() && !trimmed.chars().any(char::is_control) {
                return Some(trimmed.to_owned());
            }
        }
        pos += 18;
    }
    None
}

fn netbios_name(ip: std::net::Ipv4Addr) -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.set_read_timeout(Some(std::time::Duration::from_millis(220)))
        .ok()?;
    let query = build_nbstat_query();
    sock.send_to(&query, (ip, 137)).ok()?;
    let mut buf = [0u8; 1024];
    let (n, _) = sock.recv_from(&mut buf).ok()?;
    parse_nbstat_name(&buf[..n])
}

fn discover_mdns() -> Vec<Device> {
    use std::{
        collections::HashMap,
        net::{Ipv4Addr, SocketAddrV4, UdpSocket},
        time::{Duration, Instant},
    };
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        return Vec::new();
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
    let target: SocketAddrV4 = MDNS_ADDR.parse().unwrap();
    let query = build_mdns_ptr_query(SMB_SERVICE);
    let _ = sock.send_to(&query, target);

    let mut instances = HashMap::new();
    let mut srv = HashMap::new();
    let mut addrs: HashMap<String, Ipv4Addr> = HashMap::new();
    let mut buf = [0u8; 4096];
    let deadline = Instant::now() + Duration::from_millis(1400);
    while Instant::now() < deadline {
        if let Ok((n, _)) = sock.recv_from(&mut buf) {
            parse_mdns_smb_response(&buf[..n], &mut instances, &mut srv, &mut addrs);
        }
    }
    let mut found = Vec::new();
    for (inst, friendly) in instances {
        if let Some((host_name, port)) = srv.get(&inst) {
            let host = addrs
                .get(host_name)
                .map(ToString::to_string)
                .unwrap_or_else(|| host_name.trim_end_matches('.').to_owned());
            found.push(Device {
                name: friendly,
                host,
                port: if *port == 0 { 445 } else { *port },
            });
        }
    }
    found
}

fn local_private_subnets() -> (Vec<[u8; 3]>, HashSet<std::net::Ipv4Addr>) {
    let mut subnets = Vec::new();
    let mut own = HashSet::new();
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        if let std::net::IpAddr::V4(ip) = iface.ip()
            && ip.is_private()
        {
            own.insert(ip);
            let o = ip.octets();
            let prefix = [o[0], o[1], o[2]];
            if subnets.len() < MAX_SUBNETS && !subnets.contains(&prefix) {
                subnets.push(prefix);
            }
        }
    }
    (subnets, own)
}

pub fn discover() -> Result<Vec<Device>> {
    use std::{
        collections::BTreeMap,
        net::{Ipv4Addr, SocketAddr, TcpStream},
        time::Duration,
    };
    let (mdns_res, tcp_ips) = rayon::join(discover_mdns, || {
        let (subnets, own) = local_private_subnets();
        let candidates: Vec<Ipv4Addr> = subnets
            .into_iter()
            .flat_map(|[a, b, c]| (1u8..=254u8).map(move |d| Ipv4Addr::new(a, b, c, d)))
            .filter(|ip| !own.contains(ip))
            .collect();
        if candidates.is_empty() {
            return Vec::new();
        }
        let Some(pool) = rayon::ThreadPoolBuilder::new()
            .num_threads(64)
            .thread_name(|i| format!("smb-scan-{i}"))
            .build()
            .ok()
        else {
            return Vec::new();
        };
        pool.install(|| {
            candidates
                .into_par_iter()
                .filter(|&ip| {
                    TcpStream::connect_timeout(
                        &SocketAddr::from((ip, 445)),
                        Duration::from_millis(220),
                    )
                    .is_ok()
                })
                .collect::<Vec<_>>()
        })
    });

    let mut by_host: BTreeMap<String, Device> = BTreeMap::new();
    for dev in mdns_res {
        by_host.entry(dev.host.clone()).or_insert(dev);
    }
    let missing: Vec<Ipv4Addr> = tcp_ips
        .into_iter()
        .filter(|ip| !by_host.contains_key(&ip.to_string()))
        .collect();
    if !missing.is_empty() {
        let named: Vec<(Ipv4Addr, Option<String>)> = missing
            .into_par_iter()
            .map(|ip| (ip, netbios_name(ip)))
            .collect();
        for (ip, name) in named {
            let host = ip.to_string();
            by_host.insert(
                host.clone(),
                Device {
                    name: name.unwrap_or_else(|| host.clone()),
                    host,
                    port: 445,
                },
            );
        }
    }
    let mut devices: Vec<Device> = by_host.into_values().collect();
    devices.sort_by_key(|d| d.name.to_lowercase());
    Ok(devices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mdns_smb_records_and_nbstat_name() {
        let query = build_mdns_ptr_query(SMB_SERVICE);
        assert!(query.ends_with(&[0, 12, 0, 1]));

        // Minimal synthetic mDNS reply: PTR _smb._tcp.local -> nas._smb._tcp.local,
        // SRV nas._smb._tcp.local -> nas.local:445, A nas.local -> 192.168.1.50.
        let mut pkt = vec![0, 0, 0x84, 0, 0, 0, 0, 3, 0, 0, 0, 0];
        let push_name = |p: &mut Vec<u8>, s: &str| {
            for label in s.split('.') {
                p.push(label.len() as u8);
                p.extend_from_slice(label.as_bytes());
            }
            p.push(0);
        };
        // PTR
        push_name(&mut pkt, "_smb._tcp.local");
        pkt.extend_from_slice(&[0, 12, 0, 1, 0, 0, 0, 120]);
        let mut rdata = Vec::new();
        push_name(&mut rdata, "MyNAS._smb._tcp.local");
        pkt.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        pkt.extend_from_slice(&rdata);
        // SRV
        push_name(&mut pkt, "MyNAS._smb._tcp.local");
        pkt.extend_from_slice(&[0, 33, 0, 1, 0, 0, 0, 120]);
        let mut sdata = vec![0, 0, 0, 0, 0x01, 0xBD]; // port 445
        push_name(&mut sdata, "nas.local");
        pkt.extend_from_slice(&(sdata.len() as u16).to_be_bytes());
        pkt.extend_from_slice(&sdata);
        // A
        push_name(&mut pkt, "nas.local");
        pkt.extend_from_slice(&[0, 1, 0, 1, 0, 0, 0, 120, 0, 4, 192, 168, 1, 50]);

        let mut instances = std::collections::HashMap::new();
        let mut srv = std::collections::HashMap::new();
        let mut addrs = std::collections::HashMap::new();
        parse_mdns_smb_response(&pkt, &mut instances, &mut srv, &mut addrs);
        assert_eq!(instances.get("mynas._smb._tcp.local").map(String::as_str), Some("MyNAS"));
        assert_eq!(srv.get("mynas._smb._tcp.local"), Some(&("nas.local".into(), 445)));
        assert_eq!(addrs.get("nas.local"), Some(&std::net::Ipv4Addr::new(192, 168, 1, 50)));

        // Synthetic NBSTAT reply containing "DISKSTATION    " (0x20, unique).
        let mut nb = vec![0u8; 57];
        nb[56] = 1;
        nb.extend_from_slice(b"DISKSTATION    ");
        nb.push(0x20);
        nb.extend_from_slice(&[0x00, 0x00]);
        assert_eq!(parse_nbstat_name(&nb).as_deref(), Some("DISKSTATION"));
    }
}

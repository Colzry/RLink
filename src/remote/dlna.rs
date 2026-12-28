//! Pure-Rust UPnP / DLNA MediaServer client (SSDP discovery + SOAP Browse + HTTP Range).
//! DLNA ContentDirectory is inherently read-only.
use super::*;
use crate::i18n as lang;
use anyhow::Context;
use quick_xml::{Reader, events::Event};
use std::{
    collections::{HashMap, HashSet},
    net::{SocketAddrV4, UdpSocket},
    sync::Mutex,
    time::{Duration, Instant},
};
use ureq::{
    Body,
    http::{Request, Response},
    tls::{RootCerts, TlsConfig, TlsProvider},
};
use url::Url;

const SSDP_ADDR: &str = "239.255.255.250:1900";
const MAX_REDIRECTS: usize = 5;
const MAX_DEVICES: usize = 32;
const MAX_LIST_ENTRIES: usize = 10_000;
const BROWSE_PAGE: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub location: String,
    pub control_url: String,
}

fn check_http_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).context(lang::invalid_url())?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none(),
        lang::invalid_url()
    );
    Ok(url)
}

fn http_agent(connect_secs: u64, read_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(connect_secs)))
        .timeout_per_read(Some(Duration::from_secs(read_secs)))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn follow_http_get(
    agent: &ureq::Agent,
    method: &str,
    start: &Url,
    range: Option<&str>,
) -> Result<Response<Body>> {
    let mut current = start.clone();
    for hop in 0..=MAX_REDIRECTS {
        let mut b = Request::builder()
            .method(method)
            .uri(current.as_str())
            .header("Accept-Encoding", "identity");
        if let Some(range) = range {
            b = b.header("Range", range);
        }
        let r = agent.run(b.body(())?)?;
        let code = r.status().as_u16();
        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            ensure!(hop < MAX_REDIRECTS, lang::dav_redirect());
            let loc = r
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .context(lang::dav_redirect())?;
            let next = current.join(loc).context(lang::dav_redirect())?;
            ensure!(
                matches!(next.scheme(), "http" | "https")
                    && next.host().is_some()
                    && next.username().is_empty()
                    && next.password().is_none()
                    && !(current.scheme() == "https" && next.scheme() == "http"),
                lang::dav_redirect()
            );
            current = next;
            continue;
        }
        ensure!(r.status().is_success(), lang::dav_http(r.status()));
        return Ok(r);
    }
    anyhow::bail!(lang::dav_redirect())
}

fn local_name(bytes: &[u8]) -> &[u8] {
    bytes
        .rsplit(|&b| b == b':')
        .next()
        .unwrap_or(bytes)
}

fn decode_general_ref(e: &quick_xml::events::BytesRef<'_>) -> String {
    let Ok(raw) = e.decode() else {
        return String::new();
    };
    if let Some(hex) = raw.strip_prefix("#x").or_else(|| raw.strip_prefix("#X"))
        && let Ok(code) = u32::from_str_radix(hex, 16)
        && let Some(ch) = char::from_u32(code)
    {
        return ch.to_string();
    }
    if let Some(num) = raw.strip_prefix('#')
        && let Ok(code) = num.parse::<u32>()
        && let Some(ch) = char::from_u32(code)
    {
        return ch.to_string();
    }
    quick_xml::escape::resolve_xml_entity(&raw)
        .map(ToOwned::to_owned)
        .unwrap_or_default()
}

fn parse_device_description(xml: &str, location: &Url) -> Result<(String, String, String)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Vec<u8>> = Vec::new();
    let mut friendly_name = String::new();
    let mut friendly_done = false;
    let mut url_base = String::new();
    let mut in_service = false;
    let mut service_type = String::new();
    let mut control_url = String::new();
    let mut found: Option<(String, String)> = None;

    let push_text = |stack: &[Vec<u8>],
                     in_service: bool,
                     friendly_done: bool,
                     friendly_name: &mut String,
                     url_base: &mut String,
                     service_type: &mut String,
                     control_url: &mut String,
                     text: &str| {
        if let Some(tag) = stack.last() {
            if tag.eq_ignore_ascii_case(b"friendlyName") && !friendly_done {
                friendly_name.push_str(text);
            } else if tag.eq_ignore_ascii_case(b"URLBase") {
                url_base.push_str(text);
            } else if in_service && tag.eq_ignore_ascii_case(b"serviceType") {
                service_type.push_str(text);
            } else if in_service && tag.eq_ignore_ascii_case(b"controlURL") {
                control_url.push_str(text);
            }
        }
    };

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = local_name(e.name().as_ref()).to_vec();
                if name.eq_ignore_ascii_case(b"service") {
                    in_service = true;
                    service_type.clear();
                    control_url.clear();
                }
                stack.push(name);
            }
            Ok(Event::Text(e)) => {
                let text = e.decode().map(|s| s.into_owned()).unwrap_or_default();
                if !text.is_empty() {
                    push_text(
                        &stack,
                        in_service,
                        friendly_done,
                        &mut friendly_name,
                        &mut url_base,
                        &mut service_type,
                        &mut control_url,
                        &text,
                    );
                }
            }
            Ok(Event::GeneralRef(e)) => {
                let text = decode_general_ref(&e);
                if !text.is_empty() {
                    push_text(
                        &stack,
                        in_service,
                        friendly_done,
                        &mut friendly_name,
                        &mut url_base,
                        &mut service_type,
                        &mut control_url,
                        &text,
                    );
                }
            }
            Ok(Event::End(e)) => {
                let name = local_name(e.name().as_ref()).to_vec();
                if name.eq_ignore_ascii_case(b"friendlyName") && !friendly_name.is_empty() {
                    friendly_done = true;
                } else if name.eq_ignore_ascii_case(b"service") && in_service {
                    if found.is_none()
                        && service_type
                            .trim()
                            .starts_with("urn:schemas-upnp-org:service:ContentDirectory:")
                        && !control_url.trim().is_empty()
                    {
                        found = Some((
                            service_type.trim().to_owned(),
                            control_url.trim().to_owned(),
                        ));
                    }
                    in_service = false;
                }
                stack.pop();
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }

    let (svc_type, ctrl) = found.context(lang::dlna_no_service())?;
    let base = if !url_base.trim().is_empty() {
        check_http_url(url_base.trim()).unwrap_or_else(|_| location.clone())
    } else {
        location.clone()
    };
    let resolved = base.join(&ctrl).context(lang::invalid_url())?;
    check_http_url(resolved.as_str())?;
    let friendly = friendly_name.trim();
    let name = if friendly.is_empty() {
        location.host_str().unwrap_or("DLNA").to_owned()
    } else {
        friendly.to_owned()
    };
    Ok((name, svc_type, resolved.into()))
}

pub fn discover() -> Result<Vec<Device>> {
    let socket = UdpSocket::bind("0.0.0.0:0").context(lang::dlna_discover_failed())?;
    socket.set_read_timeout(Some(Duration::from_millis(350)))?;
    let target: SocketAddrV4 = SSDP_ADDR.parse().unwrap();
    for st in [
        "urn:schemas-upnp-org:service:ContentDirectory:1",
        "urn:schemas-upnp-org:device:MediaServer:1",
    ] {
        let msg = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: {SSDP_ADDR}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\n\r\n"
        );
        let _ = socket.send_to(msg.as_bytes(), target);
    }

    let mut locations = Vec::new();
    let mut seen = HashSet::new();
    let mut buf = [0u8; 4096];
    let deadline = Instant::now() + Duration::from_millis(2400);
    while Instant::now() < deadline && locations.len() < MAX_DEVICES {
        match socket.recv_from(&mut buf) {
            Ok((n, _)) => {
                let text = String::from_utf8_lossy(&buf[..n]);
                for line in text.lines() {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("location")
                    {
                        let loc = v.trim();
                        if check_http_url(loc).is_ok() && seen.insert(loc.to_owned()) {
                            locations.push(loc.to_owned());
                        }
                    }
                }
            }
            Err(_) => continue,
        }
    }

    let agent = http_agent(3, 3);
    let mut devices = Vec::new();
    for loc in locations {
        let Ok(url) = check_http_url(&loc) else {
            continue;
        };
        let Ok(mut res) = follow_http_get(&agent, "GET", &url, None) else {
            continue;
        };
        let Ok(xml) = res
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_string()
        else {
            continue;
        };
        if let Ok((name, _, control_url)) = parse_device_description(&xml, &url) {
            devices.push(Device {
                name,
                location: loc,
                control_url,
            });
        }
    }
    devices.sort_by_key(|a| a.name.to_lowercase());
    Ok(devices)
}

fn sanitize_name(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    out = out.trim().trim_end_matches(['.', ' ']).to_owned();
    if out.is_empty() {
        out = "item".into();
    }
    if out.len() > 200 {
        while out.len() > 200 {
            out.pop();
        }
        out = out.trim_end_matches(['.', ' ']).to_owned();
    }
    out
}

fn extension_from_protocol(protocol_info: &str, url: &str) -> &'static str {
    let p = protocol_info.to_ascii_lowercase();
    if p.contains("video/x-matroska") || p.contains("video/mkv") {
        ".mkv"
    } else if p.contains("video/mp4") {
        ".mp4"
    } else if p.contains("video/x-msvideo") || p.contains("video/avi") {
        ".avi"
    } else if p.contains("video/mp2t") {
        ".ts"
    } else if p.contains("video/quicktime") {
        ".mov"
    } else if p.contains("video/webm") {
        ".webm"
    } else if p.contains("audio/mpeg") {
        ".mp3"
    } else if p.contains("audio/flac") {
        ".flac"
    } else if p.contains("audio/mp4") {
        ".m4a"
    } else if p.contains("audio/x-wav") || p.contains("audio/wav") {
        ".wav"
    } else if p.contains("image/jpeg") {
        ".jpg"
    } else if p.contains("image/png") {
        ".png"
    } else {
        let path = Url::parse(url)
            .ok()
            .map(|u| u.path().to_ascii_lowercase())
            .unwrap_or_default();
        for ext in [
            ".mkv", ".mp4", ".avi", ".ts", ".mov", ".webm", ".mp3", ".flac", ".m4a", ".wav", ".jpg",
            ".png",
        ] {
            if path.ends_with(ext) {
                return ext;
            }
        }
        ""
    }
}

fn unique_name(base: &str, ext: &str, used: &mut HashSet<String>) -> String {
    let full = if !ext.is_empty() && !base.to_ascii_lowercase().ends_with(ext) {
        format!("{base}{ext}")
    } else {
        base.to_owned()
    };
    if used.insert(full.to_ascii_lowercase()) {
        return full;
    }
    let stem = if !ext.is_empty() {
        full.strip_suffix(ext).unwrap_or(&full)
    } else {
        &full
    };
    for i in 2..=9999 {
        let cand = format!("{stem} ({i}){ext}");
        if used.insert(cand.to_ascii_lowercase()) {
            return cand;
        }
    }
    full
}

#[derive(Clone)]
struct RawEntry {
    dir: bool,
    id: String,
    title: String,
    url: String,
    size: u64,
    protocol_info: String,
}

fn attr_value(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        a.key
            .as_ref()
            .eq_ignore_ascii_case(key)
            .then(|| a.unescape_value().ok().map(|v| v.into_owned()))
            .flatten()
    })
}

struct PendingItem {
    dir: bool,
    id: String,
    title: String,
    resources: Vec<(String, u64, String)>,
}

fn parse_didl(xml: &str) -> Vec<RawEntry> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = Vec::new();
    let mut current: Option<PendingItem> = None;
    let mut in_title = false;
    let mut cur_res: Option<(u64, String, String)> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let tag = e.name();
                let name = local_name(tag.as_ref());
                if name.eq_ignore_ascii_case(b"container") {
                    let id = attr_value(&e, b"id").unwrap_or_default();
                    current = Some(PendingItem {
                        dir: true,
                        id,
                        title: String::new(),
                        resources: Vec::new(),
                    });
                } else if name.eq_ignore_ascii_case(b"item") {
                    let id = attr_value(&e, b"id").unwrap_or_default();
                    current = Some(PendingItem {
                        dir: false,
                        id,
                        title: String::new(),
                        resources: Vec::new(),
                    });
                } else if name.eq_ignore_ascii_case(b"title") {
                    in_title = true;
                } else if name.eq_ignore_ascii_case(b"res") {
                    let size = attr_value(&e, b"size")
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0);
                    let proto = attr_value(&e, b"protocolInfo").unwrap_or_default();
                    cur_res = Some((size, proto, String::new()));
                }
            }
            Ok(Event::Text(e)) => {
                let Ok(text) = e.decode() else {
                    continue;
                };
                if let Some(item) = current.as_mut() {
                    if in_title {
                        item.title.push_str(&text);
                    } else if let Some((_, _, url_buf)) = cur_res.as_mut() {
                        url_buf.push_str(&text);
                    }
                }
            }
            Ok(Event::GeneralRef(e)) => {
                let text = decode_general_ref(&e);
                if let Some(item) = current.as_mut() {
                    if in_title {
                        item.title.push_str(&text);
                    } else if let Some((_, _, url_buf)) = cur_res.as_mut() {
                        url_buf.push_str(&text);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let tag = e.name();
                let name = local_name(tag.as_ref());
                if name.eq_ignore_ascii_case(b"title") {
                    in_title = false;
                } else if name.eq_ignore_ascii_case(b"res") {
                    if let Some((size, proto, url)) = cur_res.take()
                        && let Some(item) = current.as_mut()
                        && !url.trim().is_empty()
                    {
                        item.resources.push((url.trim().to_owned(), size, proto));
                    }
                } else if (name.eq_ignore_ascii_case(b"container")
                    || name.eq_ignore_ascii_case(b"item"))
                    && let Some(item) = current.take()
                {
                    if item.dir {
                        if !item.id.is_empty() {
                            out.push(RawEntry {
                                dir: true,
                                id: item.id,
                                title: item.title.trim().to_owned(),
                                url: String::new(),
                                size: 0,
                                protocol_info: String::new(),
                            });
                        }
                    } else if let Some((url, size, protocol_info)) = item
                        .resources
                        .into_iter()
                        .filter(|(u, _, p)| {
                            check_http_url(u).is_ok()
                                && !p.to_ascii_uppercase().contains("JPEG_TN")
                                && !p.to_ascii_uppercase().contains("PNG_TN")
                        })
                        .max_by_key(|(_, size, proto)| {
                            let media_bonus = if proto.starts_with("http-get:*:video/")
                                || proto.starts_with("http-get:*:audio/")
                            {
                                1u8
                            } else {
                                0u8
                            };
                            (media_bonus, *size)
                        })
                    {
                        out.push(RawEntry {
                            dir: false,
                            id: item.id,
                            title: item.title.trim().to_owned(),
                            url,
                            size,
                            protocol_info,
                        });
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    out
}

fn parse_browse_response(soap_xml: &str) -> Result<(String, usize, usize)> {
    let mut reader = Reader::from_str(soap_xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Vec<u8>> = Vec::new();
    let mut result_xml = String::new();
    let mut returned = 0usize;
    let mut total = 0usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                stack.push(local_name(e.name().as_ref()).to_vec());
            }
            Ok(Event::Text(e)) => {
                let text = e.decode().map(|s| s.into_owned()).unwrap_or_default();
                if let Some(tag) = stack.last() {
                    if tag.eq_ignore_ascii_case(b"Result") {
                        result_xml.push_str(&text);
                    } else if tag.eq_ignore_ascii_case(b"NumberReturned") {
                        returned = text.trim().parse().unwrap_or(0);
                    } else if tag.eq_ignore_ascii_case(b"TotalMatches") {
                        total = text.trim().parse().unwrap_or(0);
                    }
                }
            }
            Ok(Event::CData(e)) => {
                if let Some(tag) = stack.last()
                    && tag.eq_ignore_ascii_case(b"Result")
                    && let Ok(text) = e.decode()
                {
                    result_xml.push_str(&text);
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if let Some(tag) = stack.last()
                    && tag.eq_ignore_ascii_case(b"Result")
                {
                    result_xml.push_str(&decode_general_ref(&e));
                }
            }
            Ok(Event::End(_)) => {
                stack.pop();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(e).context(lang::dlna_xml()),
            _ => {}
        }
    }
    Ok((result_xml, returned, total))
}

#[derive(Clone)]
enum Node {
    Dir(String),
    File { url: Url, size: u64 },
}

pub struct Dlna {
    control_url: Url,
    service_type: String,
    agent: ureq::Agent,
    nodes: Mutex<HashMap<String, Node>>,
}

impl Dlna {
    pub fn new(p: &Profile) -> Result<Self> {
        let location = p.dav_url()?;
        let agent = http_agent(12, 30);
        let mut res = follow_http_get(&agent, "GET", &location, None)
            .context(lang::dlna_connect())?;
        let xml = res
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_string()
            .context(lang::dlna_xml())?;
        let (_, service_type, control_url) = parse_device_description(&xml, &location)?;
        let control_url = check_http_url(&control_url)?;
        let mut nodes = HashMap::new();
        nodes.insert(String::new(), Node::Dir("0".into()));
        Ok(Self {
            control_url,
            service_type,
            agent,
            nodes: Mutex::new(nodes),
        })
    }

    fn browse_once(&self, object_id: &str, start: usize, count: usize) -> Result<String> {
        let escaped_id = quick_xml::escape::escape(object_id);
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:Browse xmlns:u="{}">
      <ObjectID>{escaped_id}</ObjectID>
      <BrowseFlag>BrowseDirectChildren</BrowseFlag>
      <Filter>*</Filter>
      <StartingIndex>{start}</StartingIndex>
      <RequestedCount>{count}</RequestedCount>
      <SortCriteria></SortCriteria>
    </u:Browse>
  </s:Body>
</s:Envelope>"#,
            self.service_type
        );
        let action = format!("\"{}#Browse\"", self.service_type);
        let mut res = self
            .agent
            .post(self.control_url.as_str())
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPAction", action)
            .send(body)
            .context(lang::dlna_connect())?;
        ensure!(res.status().is_success(), lang::dav_http(res.status()));
        res.body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_string()
            .context(lang::dlna_xml())
    }

    fn resolve_dir_id(&self, path: &str) -> Result<String> {
        let clean = path.trim_matches('/');
        if clean.is_empty() {
            return Ok("0".into());
        }
        if let Some(Node::Dir(id)) = self.nodes.lock().unwrap().get(clean).cloned() {
            return Ok(id);
        }
        let parent = clean.rsplit_once('/').map_or("", |(p, _)| p);
        self.list(parent)?;
        match self.nodes.lock().unwrap().get(clean).cloned() {
            Some(Node::Dir(id)) => Ok(id),
            _ => anyhow::bail!(lang::not_dir()),
        }
    }

    fn resolve_file(&self, path: &str) -> Result<(Url, u64)> {
        let clean = path.trim_matches('/');
        if let Some(Node::File { url, size }) = self.nodes.lock().unwrap().get(clean).cloned() {
            return Ok((url, size));
        }
        let parent = clean.rsplit_once('/').map_or("", |(p, _)| p);
        self.list(parent)?;
        match self.nodes.lock().unwrap().get(clean).cloned() {
            Some(Node::File { url, size }) => Ok((url, size)),
            _ => anyhow::bail!(lang::not_file()),
        }
    }
}

impl Remote for Dlna {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let clean = path.trim_matches('/');
        let object_id = self.resolve_dir_id(clean)?;
        let mut raw_entries = Vec::new();
        let mut start = 0usize;
        loop {
            let soap = self.browse_once(&object_id, start, BROWSE_PAGE)?;
            let (didl, returned, total) = parse_browse_response(&soap)?;
            if returned == 0 {
                break;
            }
            raw_entries.extend(parse_didl(&didl));
            start += returned;
            if (total > 0 && start >= total) || raw_entries.len() >= MAX_LIST_ENTRIES {
                break;
            }
        }
        let mut used = HashSet::new();
        let mut entries = Vec::with_capacity(raw_entries.len());
        let mut map = self.nodes.lock().unwrap();
        for raw in raw_entries {
            let base = sanitize_name(&raw.title);
            if raw.dir {
                let name = unique_name(&base, "", &mut used);
                let child = if clean.is_empty() {
                    name.clone()
                } else {
                    format!("{clean}/{name}")
                };
                map.insert(child, Node::Dir(raw.id));
                entries.push(Entry {
                    name,
                    dir: true,
                    size: 0,
                });
            } else {
                let Ok(url) = check_http_url(&raw.url) else {
                    continue;
                };
                let ext = extension_from_protocol(&raw.protocol_info, raw.url.as_str());
                let name = unique_name(&base, ext, &mut used);
                let size = if raw.size > 0 {
                    raw.size
                } else {
                    follow_http_get(&self.agent, "HEAD", &url, None)
                        .ok()
                        .and_then(|r| {
                            r.headers()
                                .get("Content-Length")?
                                .to_str()
                                .ok()?
                                .parse::<u64>()
                                .ok()
                        })
                        .unwrap_or(0)
                };
                let child = if clean.is_empty() {
                    name.clone()
                } else {
                    format!("{clean}/{name}")
                };
                map.insert(child, Node::File { url, size });
                entries.push(Entry {
                    name,
                    dir: false,
                    size,
                });
            }
        }
        Ok(entries)
    }

    fn reader(&self, path: &str, offset: u64, end: u64) -> Result<Stream> {
        ensure!(end > offset, lang::wrong_offset());
        let (url, _) = self.resolve_file(path)?;
        let range = format!("bytes={offset}-{}", end - 1);
        let res = follow_http_get(&self.agent, "GET", &url, Some(&range))?;
        let len = res
            .headers()
            .get("Content-Length")
            .and_then(|h| h.to_str().ok()?.parse::<u64>().ok());
        let response_end = match res.status().as_u16() {
            206 => {
                let value = res
                    .headers()
                    .get("Content-Range")
                    .context(lang::missing_range())?
                    .to_str()?;
                let (start, last) = value
                    .strip_prefix("bytes ")
                    .and_then(|s| s.split_once('/'))
                    .and_then(|(span, _)| span.split_once('-'))
                    .context(lang::wrong_offset())?;
                let stop = last
                    .parse::<u64>()?
                    .checked_add(1)
                    .context(lang::wrong_offset())?;
                ensure!(
                    start.parse::<u64>()? == offset && stop > offset,
                    lang::wrong_offset()
                );
                stop
            }
            200 if offset == 0 => len.unwrap_or(u64::MAX),
            200 => anyhow::bail!(lang::range_unsupported()),
            _ => anyhow::bail!(lang::wrong_offset()),
        };
        Ok(Stream::Sequential {
            data: Box::new(res.into_body().into_reader()),
            end: response_end,
        })
    }

    fn put(&self, _: &str, _: File) -> Result<()> {
        anyhow::bail!(lang::dlna_readonly())
    }
    fn mkdir(&self, _: &str) -> Result<()> {
        anyhow::bail!(lang::dlna_readonly())
    }
    fn delete(&self, _: &str, _: bool) -> Result<()> {
        anyhow::bail!(lang::dlna_readonly())
    }
    fn rename(&self, _: &str, _: &str) -> Result<()> {
        anyhow::bail!(lang::dlna_readonly())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_device_description_and_didl_entries() -> Result<()> {
        let desc = r#"<?xml version="1.0"?>
        <root xmlns="urn:schemas-upnp-org:device-1-0">
          <device>
            <friendlyName>Living Room NAS</friendlyName>
            <serviceList>
              <service>
                <serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>
                <controlURL>/ctl/ContentDir</controlURL>
              </service>
            </serviceList>
          </device>
        </root>"#;
        let loc = Url::parse("http://192.168.1.20:8200/rootDesc.xml")?;
        let (name, svc, ctrl) = parse_device_description(desc, &loc)?;
        assert_eq!(name, "Living Room NAS");
        assert_eq!(svc, "urn:schemas-upnp-org:service:ContentDirectory:1");
        assert_eq!(ctrl, "http://192.168.1.20:8200/ctl/ContentDir");

        let didl = r#"<DIDL-Lite xmlns:dc="http://purl.org/dc/elements/1.1/">
          <container id="64"><dc:title>Movies: 4K/HDR</dc:title></container>
          <item id="123">
            <dc:title>Fast &amp; Furious</dc:title>
            <res protocolInfo="http-get:*:image/jpeg:DLNA.ORG_PN=JPEG_TN" size="1234">http://192.168.1.20:8200/thumb.jpg</res>
            <res protocolInfo="http-get:*:video/x-matroska:*" size="987654321">http://192.168.1.20:8200/media/123.mkv?a=1&amp;b=2</res>
          </item>
        </DIDL-Lite>"#;
        let entries = parse_didl(didl);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].dir);
        assert_eq!(sanitize_name(&entries[0].title), "Movies_ 4K_HDR");
        assert!(!entries[1].dir);
        assert_eq!(entries[1].title, "Fast & Furious");
        assert_eq!(entries[1].size, 987654321);
        assert_eq!(
            entries[1].url,
            "http://192.168.1.20:8200/media/123.mkv?a=1&b=2"
        );
        assert_eq!(
            extension_from_protocol(&entries[1].protocol_info, &entries[1].url),
            ".mkv"
        );
        Ok(())
    }

    #[test]
    fn deduplicates_names_and_parses_browse_soap() -> Result<()> {
        let mut used = HashSet::new();
        assert_eq!(unique_name("Movie", ".mp4", &mut used), "Movie.mp4");
        assert_eq!(unique_name("Movie", ".mp4", &mut used), "Movie (2).mp4");
        let soap = r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:BrowseResponse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1"><Result>&lt;DIDL-Lite&gt;&lt;/DIDL-Lite&gt;</Result><NumberReturned>1</NumberReturned><TotalMatches>5</TotalMatches></u:BrowseResponse></s:Body></s:Envelope>"#;
        let (didl, returned, total) = parse_browse_response(soap)?;
        assert_eq!(didl, "<DIDL-Lite></DIDL-Lite>");
        assert_eq!((returned, total), (1, 5));
        Ok(())
    }
}

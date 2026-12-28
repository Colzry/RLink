use super::*;
use crate::i18n as lang;
use anyhow::Context;
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use ureq::{
    Body,
    http::{Request, Response, request::Builder},
    tls::{RootCerts, TlsConfig, TlsProvider},
};
use url::Url;

#[derive(Deserialize)]
struct Listing {
    #[serde(rename = "response", default)]
    items: Vec<Item>,
}
#[derive(Deserialize)]
struct Item {
    href: String,
    #[serde(default)]
    propstat: Vec<Props>,
}
#[derive(Deserialize)]
struct Props {
    status: String,
    prop: PropsData,
}
#[derive(Deserialize)]
struct PropsData {
    resourcetype: Option<Resource>,
    getcontentlength: Option<String>,
}
#[derive(Deserialize)]
struct Resource {
    collection: Option<()>,
}

struct CachedRedirect {
    url: Url,
    allow_auth: bool,
    expires: Instant,
}

pub struct Dav {
    base: Url,
    auth: Option<String>,
    http: ureq::Agent,
    ignores_end: AtomicBool,
    redirects: Mutex<HashMap<String, CachedRedirect>>,
}
const MAX_REDIRECTS: usize = 5;
const REDIRECT_TTL: Duration = Duration::from_secs(90);
const MAX_CACHED_REDIRECTS: usize = 64;

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str()
            .zip(b.host_str())
            .is_some_and(|(ha, hb)| ha.eq_ignore_ascii_case(hb))
        && a.port_or_known_default() == b.port_or_known_default()
}

impl Dav {
    pub fn new(p: &Profile) -> Result<Self> {
        let mut base = p.dav_url()?;
        if !base.path().ends_with('/') {
            base.path_segments_mut().unwrap().push("");
        }
        let http = ureq::Agent::config_builder()
            .allow_non_standard_methods(true)
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(12)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .timeout_per_write(Some(Duration::from_secs(30)))
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .build()
            .into();
        Ok(Self {
            base,
            http,
            ignores_end: AtomicBool::new(false),
            auth: (!p.user.is_empty()).then(|| crate::engine::auth(p)),
            redirects: Mutex::default(),
        })
    }
    fn url(&self, path: &str) -> Url {
        let mut url = self.base.clone();
        if !path.is_empty() {
            url.path_segments_mut()
                .unwrap()
                .pop_if_empty()
                .extend(path.split('/'));
        }
        url
    }
    fn req(&self, method: &str, path: &str) -> Builder {
        let mut b = Request::builder()
            .method(method)
            .uri(self.url(path).as_str())
            .header("Accept-Encoding", "identity");
        if let Some(auth) = &self.auth {
            b = b.header("Authorization", auth)
        }
        b
    }
    fn send(&self, b: Builder, data: impl ureq::AsSendBody) -> Result<Response<Body>> {
        let r = self.http.run(b.body(data)?)?;
        ensure!(r.status().is_success(), lang::dav_http(r.status()));
        Ok(r)
    }
    fn cached_redirect(&self, path: &str) -> Option<(Url, bool)> {
        let mut cache = self.redirects.lock().unwrap();
        let entry = cache.get(path)?;
        if Instant::now() < entry.expires {
            Some((entry.url.clone(), entry.allow_auth))
        } else {
            cache.remove(path);
            None
        }
    }
    fn store_redirect(&self, path: &str, url: Url, allow_auth: bool) {
        let mut cache = self.redirects.lock().unwrap();
        let now = Instant::now();
        cache.retain(|_, v| now < v.expires);
        if cache.len() >= MAX_CACHED_REDIRECTS
            && !cache.contains_key(path)
            && let Some(oldest) = cache
                .iter()
                .min_by_key(|(_, v)| v.expires)
                .map(|(k, _)| k.clone())
        {
            cache.remove(&oldest);
        }
        cache.insert(
            path.to_owned(),
            CachedRedirect {
                url,
                allow_auth,
                expires: now + REDIRECT_TTL,
            },
        );
    }
    fn invalidate_redirect(&self, path: &str) {
        self.redirects.lock().unwrap().remove(path);
    }
    fn follow_read(
        &self,
        start: Url,
        mut allow_auth: bool,
        method: &str,
        range: Option<&str>,
    ) -> Result<(Response<Body>, Url, bool, bool)> {
        let mut current = start;
        let mut hopped = false;
        for hop in 0..=MAX_REDIRECTS {
            let mut b = Request::builder()
                .method(method)
                .uri(current.as_str())
                .header("Accept-Encoding", "identity");
            if let Some(range) = range {
                b = b.header("Range", range);
            }
            if allow_auth && let Some(auth) = &self.auth {
                b = b.header("Authorization", auth);
            }
            let r = self.http.run(b.body(())?)?;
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
                allow_auth &= same_origin(&current, &next);
                current = next;
                hopped = true;
                continue;
            }
            return Ok((r, current, allow_auth, hopped));
        }
        anyhow::bail!(lang::dav_redirect())
    }
    // Follow safe GET/HEAD redirects (e.g. OpenList 302_redirect to cloud CDNs)
    // without leaking Authorization credentials across origins. Cache final GET
    // targets briefly so sequential video reads skip repeated 302 round trips.
    fn send_read(&self, method: &str, path: &str, range: Option<&str>) -> Result<Response<Body>> {
        if method == "GET"
            && let Some((cached_url, cached_auth)) = self.cached_redirect(path)
        {
            match self.follow_read(cached_url, cached_auth, method, range) {
                Ok((r, final_url, final_auth, hopped)) if r.status().is_success() => {
                    if hopped {
                        self.store_redirect(path, final_url, final_auth);
                    }
                    return Ok(r);
                }
                Ok((r, _, _, _))
                    if matches!(r.status().as_u16(), 401 | 403 | 404 | 410 | 416) =>
                {
                    self.invalidate_redirect(path);
                }
                Ok((r, _, _, _)) => anyhow::bail!(lang::dav_http(r.status())),
                Err(_) => {
                    self.invalidate_redirect(path);
                }
            }
        }
        let initial = self.url(path);
        let (r, final_url, final_auth, hopped) =
            self.follow_read(initial, self.auth.is_some(), method, range)?;
        ensure!(r.status().is_success(), lang::dav_http(r.status()));
        if method == "GET" && hopped {
            self.store_redirect(path, final_url, final_auth);
        }
        Ok(r)
    }
}
impl Remote for Dav {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let dir = if path.is_empty() {
            String::new()
        } else {
            format!("{path}/")
        };
        let b = self
            .req("PROPFIND", &dir)
            .header("Depth", "1")
            .header("Content-Type", "application/xml; charset=utf-8");
        let mut response=self.send(b,r#"<D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/><D:getcontentlength/></D:prop></D:propfind>"#)?;
        let xml = response
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_string()?;
        let listing: Listing = quick_xml::de::from_str(&xml).context(lang::dav_xml())?;
        let base = self.url(&dir);
        let decode = |s: &str| -> Result<String> {
            Ok(percent_encoding::percent_decode_str(s)
                .decode_utf8()?
                .into_owned())
        };
        let parent = decode(base.path())?;
        let mut entries = Vec::new();
        for item in listing.items {
            let href = base.join(&item.href)?;
            let full = decode(href.path())?;
            let trimmed = full.trim_end_matches('/');
            if trimmed == parent.trim_end_matches('/') {
                continue;
            }
            let Some(name) = trimmed.strip_prefix(&parent) else {
                continue;
            };
            if name.contains('/') {
                continue;
            }
            let mut size = None;
            let mut dir = full.ends_with('/');
            for props in item.propstat.iter().filter(|v| v.status.contains(" 200")) {
                if props
                    .prop
                    .resourcetype
                    .as_ref()
                    .is_some_and(|r| r.collection.is_some())
                {
                    dir = true;
                }
                if let Some(len) = &props.prop.getcontentlength {
                    size = len.trim().parse().ok()
                }
            }
            let size = if dir {
                0
            } else if let Some(size) = size {
                size
            } else {
                let file = format!(
                    "{}{name}",
                    if path.is_empty() {
                        String::new()
                    } else {
                        format!("{path}/")
                    }
                );
                self.send_read("HEAD", &file, None)?
                    .headers()
                    .get("Content-Length")
                    .context(lang::file_size())?
                    .to_str()?
                    .parse()?
            };
            entries.push(Entry {
                name: name.into(),
                dir,
                size,
            });
        }
        Ok(entries)
    }
    fn reader(&self, path: &str, offset: u64, end: u64) -> Result<Stream> {
        ensure!(end > offset, lang::wrong_offset());
        // Some servers send the entire remainder even when Content-Range
        // claims a bounded response. Ask those for a resumable stream instead.
        let open = self.ignores_end.load(Ordering::Relaxed);
        let range = if open {
            format!("bytes={offset}-")
        } else {
            format!("bytes={offset}-{}", end - 1)
        };
        let res = self.send_read("GET", path, Some(&range))?;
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
                if !open && (stop > end || len.is_some_and(|n| n > stop - offset)) {
                    self.ignores_end.store(true, Ordering::Relaxed);
                }
                stop
            }
            200 if offset == 0 => len.unwrap_or(u64::MAX),
            // Never download and discard an entire video prefix on seek.
            200 => anyhow::bail!(lang::range_unsupported()),
            _ => anyhow::bail!(lang::wrong_offset()),
        };
        Ok(Stream::Sequential {
            data: Box::new(res.into_body().into_reader()),
            end: response_end,
        })
    }
    fn put(&self, path: &str, file: File) -> Result<()> {
        self.invalidate_redirect(path);
        self.send(
            self.req("PUT", path)
                .header("Content-Length", file.metadata()?.len()),
            file,
        )?;
        Ok(())
    }
    fn mkdir(&self, path: &str) -> Result<()> {
        self.send(self.req("MKCOL", path), ())?;
        Ok(())
    }
    fn delete(&self, path: &str, _: bool) -> Result<()> {
        self.invalidate_redirect(path);
        self.send(self.req("DELETE", path), ())?;
        Ok(())
    }
    fn rename(&self, path: &str, to: &str) -> Result<()> {
        self.invalidate_redirect(path);
        self.invalidate_redirect(to);
        self.send(
            self.req("MOVE", path)
                .header("Destination", self.url(to).as_str())
                .header("Overwrite", "F"),
            (),
        )?;
        Ok(())
    }
}

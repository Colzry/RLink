use super::*;
use crate::i18n as lang;
use anyhow::Context;
use serde::Deserialize;
use std::{io, time::Duration};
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

pub struct Dav {
    base: Url,
    auth: Option<String>,
    http: ureq::Agent,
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
            auth: (!p.user.is_empty()).then(|| crate::engine::auth(p)),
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
                self.send(self.req("HEAD", &file), ())?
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
    fn reader(&self, path: &str, offset: u64) -> Result<Box<dyn Read + Send>> {
        // Never request a bounded prefix: some servers ignore bytes=0-N.
        let mut b = self.req("GET", path);
        if offset > 0 {
            b = b.header("Range", format!("bytes={offset}-"));
        }
        let res = self.send(b, ())?;
        if res.status() == 206 {
            let range = res
                .headers()
                .get("Content-Range")
                .context(lang::missing_range())?
                .to_str()?;
            ensure!(
                range.starts_with(&format!("bytes {offset}-")),
                lang::wrong_offset()
            );
        }
        let skip = offset != 0 && res.status() == 200;
        let mut stream = res.into_body().into_reader();
        if skip {
            ensure!(
                io::copy(&mut stream.by_ref().take(offset), &mut io::sink())? == offset,
                lang::changed()
            );
        }
        Ok(Box::new(stream))
    }
    fn put(&self, path: &str, file: File) -> Result<()> {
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
        self.send(self.req("DELETE", path), ())?;
        Ok(())
    }
    fn rename(&self, path: &str, to: &str) -> Result<()> {
        self.send(
            self.req("MOVE", path)
                .header("Destination", self.url(to).as_str())
                .header("Overwrite", "F"),
            (),
        )?;
        Ok(())
    }
}

//! The game's browser build, served beside the accounts (`--game DIR`).
//! It's read once, at the start: its files don't change under a player, and
//! there's no path to be led astray by.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Context;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::prelude::*;
use brickstead_common::auth;
use sha2::{Digest, Sha256};

/// The game runs wasm, in workers too, and talks to servers anywhere.
const POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
    connect-src 'self' https:; worker-src 'self' blob:; \
    base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

struct File {
    kind: &'static str,
    plain: Bytes,
    /// The same, compressed with Brotli, if there was a `.br` beside it.
    brotli: Option<Bytes>,
    /// Changes with what's in it.
    tag: String,
}

pub struct Files(HashMap<String, File>);

fn kind(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        Some("ogg") => "audio/ogg",
        _ => "application/octet-stream",
    }
}

fn read(dir: &Path, at: &str, out: &mut HashMap<String, Bytes>) -> anyhow::Result<()> {
    let entries = std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?;
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let at = format!("{at}/{name}");
        if path.is_dir() {
            read(&path, &at, out)?;
        } else {
            let bytes =
                std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            out.insert(at, bytes.into());
        }
    }
    Ok(())
}

/// Whether what's at `path` never changes: what's in it is in its name
/// (`web/pack.sh`).
fn lasts(path: &str) -> bool {
    path.starts_with("/game/") || path.starts_with("/sounds/")
}

/// `page` with the hashes of the wasm it has browsers get from `cdn`: that
/// runs as this website, so it's to be what's here, whatever the CDN says.
fn with_hashes(mut page: String, cdn: &str, all: &HashMap<String, Bytes>) -> String {
    for (path, wasm) in all.iter().filter(|(p, _)| p.ends_with(".wasm")) {
        let hash = format!(
            "sha256-{}",
            BASE64_STANDARD.encode(Sha256::digest(wasm.as_ref()))
        );
        // (Said where it's fetched to be run: preloading takes no hash.)
        let there = format!("data-wasm=\"{cdn}{path}\"");
        page = page.replace(&there, &format!("{there} data-wasm-hash=\"{hash}\""));
    }
    page
}

impl Files {
    /// Those in `dir`. With `cdn`, the page has the browser get the game's
    /// large files from there: it's to have what's kept for good here
    /// ([`lasts`]), at the same paths.
    pub fn load(dir: &Path, cdn: Option<&str>) -> anyhow::Result<Self> {
        let mut all = HashMap::new();
        read(dir, "", &mut all)?;
        if let (Some(cdn), Some(page)) = (cdn, all.get("/play.html")) {
            let page = String::from_utf8_lossy(page);
            let page = (page.split_inclusive('"').map(|part| {
                let large = part.starts_with("/sounds/") || part.ends_with(".wasm\"");
                if large && lasts(part) {
                    format!("{cdn}{part}")
                } else {
                    part.to_string()
                }
            }))
            .collect::<String>();
            let page = with_hashes(page, cdn, &all);
            all.insert("/play.html".into(), page.into());
            all.remove("/play.html.br");
        }
        let mut files = HashMap::new();
        for (path, plain) in &all {
            if path.ends_with(".br") {
                continue;
            }
            // Pages go by their name alone.
            files.insert(
                path.strip_suffix(".html").unwrap_or(path).to_string(),
                File {
                    kind: kind(path),
                    plain: plain.clone(),
                    brotli: all.get(&format!("{path}.br")).cloned(),
                    tag: auth::hex(&Sha256::digest(plain)[..16]),
                },
            );
        }
        let index = files
            .remove("/index")
            .with_context(|| format!("there's no index.html in {}", dir.display()))?;
        files.insert("/".into(), index);
        Ok(Self(files))
    }

    pub fn get(&self, path: &str, asked: &HeaderMap) -> Response {
        let Some(file) = self.0.get(path) else {
            return (StatusCode::NOT_FOUND, "there's nothing here").into_response();
        };
        let says = |name, what: &str| {
            asked
                .get_all(name)
                .iter()
                .filter_map(|v| v.to_str().ok())
                .flat_map(|v| v.split(','))
                // (Proxies that compress what passes mark its tag as weak.)
                .any(|v| v.trim().trim_start_matches("W/") == what)
        };
        let brotli = file
            .brotli
            .as_ref()
            .filter(|_| says(header::ACCEPT_ENCODING, "br"));
        let tag = match brotli {
            Some(_) => format!("\"{}-br\"", file.tag),
            None => format!("\"{}\"", file.tag),
        };
        let mut response = if says(header::IF_NONE_MATCH, &tag) {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            Response::new(Body::from(brotli.unwrap_or(&file.plain).clone()))
        };
        let headers = response.headers_mut();
        let mut set = |name, value| headers.insert(name, HeaderValue::from_static(value));
        set(header::CONTENT_TYPE, file.kind);
        if lasts(path) {
            set(header::CACHE_CONTROL, "public, max-age=31536000, immutable");
            // A CDN passes these on: the game may get them from there.
            set(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
            set(
                header::HeaderName::from_static("cross-origin-resource-policy"),
                "cross-origin",
            );
        } else {
            // Kept, but asked after each time.
            set(header::CACHE_CONTROL, "no-cache");
        }
        set(header::VARY, "accept-encoding");
        set(header::CONTENT_SECURITY_POLICY, POLICY);
        // Browsers let threads share memory only in pages with these.
        set(
            header::HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        );
        set(
            header::HeaderName::from_static("cross-origin-embedder-policy"),
            "require-corp",
        );
        if brotli.is_some() {
            set(header::CONTENT_ENCODING, "br");
        }
        headers.insert(header::ETAG, tag.parse().expect("hex"));
        response
    }
}

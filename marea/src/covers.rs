//! Pictures and animated covers from TIDAL, kept in the same folder as Swell keeps its own.

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::sync::Semaphore;

use crate::{api, reach::Reach};

const HOST: &str = "https://resources.tidal.com";
/// Pictures being fetched at once.
const AT_ONCE: usize = 6;
/// No animated cover is anywhere near this; it is held in memory while it comes.
const LARGEST: usize = 64 * 1024 * 1024;

/// How long after a picture did not come it is asked for again.
pub const AGAIN: Duration = Duration::from_secs(5);
/// How many times more the cover of the song that plays is asked for.
const TIMES: usize = 5;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Picture {
    Cover(String),
    Artist(String),
    Playlist(String),
    /// A whole address: mixes keep their pictures somewhere else.
    Url(String),
}

impl Picture {
    /// The name of its file and its address. Both are made from what TIDAL sends, so nothing
    /// but its ids and its own hosts passes.
    fn place(&self, size: u32) -> Result<(String, String)> {
        let (kind, id) = match self {
            Self::Cover(id) => ("", id),
            Self::Artist(id) => ("artist-", id),
            Self::Playlist(id) => ("playlist-", id),
            Self::Url(url) => {
                ensure!(is_tidals(url), "not an address of TIDAL's");
                let digest = Sha256::digest(url.as_bytes());
                let name: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
                return Ok((format!("url/{name}.jpg"), url.clone()));
            }
        };
        check(id)?;
        let path = id.replace('-', "/");
        Ok((
            format!("{kind}{size}/{id}.jpg"),
            format!("{HOST}/images/{path}/{size}x{size}.jpg"),
        ))
    }
}

fn is_tidals(url: &str) -> bool {
    let Ok(url) = url::Url::parse(url) else {
        return false;
    };
    url.scheme() == "https"
        && url.port().is_none()
        && is_tidals_host(url.host_str().unwrap_or_default())
}

pub fn is_tidals_host(host: &str) -> bool {
    ["tidal.com", "tidalhifi.com"].iter().any(|own| {
        host.strip_suffix(own)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    })
}

fn folder() -> PathBuf {
    glib::user_cache_dir().join("swell-player").join("covers")
}

fn http() -> &'static reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(|| {
        api::http_builder()
            .dns_resolver(Reach::default())
            .build()
            .expect("failed to build the HTTP client")
    })
}

/// TIDAL's ids are UUIDs. They become file names, so nothing else passes.
fn check(id: &str) -> Result<()> {
    let fine =
        (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    ensure!(fine, "not an image id");
    Ok(())
}

/// The size of cover for the sun of a window this tall.
pub fn sun(tall: f32) -> u32 {
    if tall * 0.72 > 700.0 { 1280 } else { 640 }
}

/// A picture `size` wide: 160, 320, 640, or 1280 for covers.
pub async fn picture(picture: &Picture, size: u32) -> Result<Vec<u8>> {
    static TURN: Semaphore = Semaphore::const_new(AT_ONCE);
    let (file, url) = picture.place(size)?;
    let path = folder().join(file);
    let _turn = TURN.acquire().await?;
    if let Ok(bytes) = tokio::fs::read(&path).await {
        return Ok(bytes);
    }
    let bytes = download(&url, 15).await?;
    ensure!(image::guess_format(&bytes).is_ok(), "not a picture");
    if let Err(err) = store(&path, &bytes).await {
        log::debug!("could not keep a cover: {err:#}");
    }
    Ok(bytes)
}

/// Whether TIDAL answered that there is no such picture, so asking again is of no use.
pub fn is_missing(err: &anyhow::Error) -> bool {
    (err.downcast_ref::<reqwest::Error>())
        .and_then(|err| err.status())
        .is_some_and(|status| status.is_client_error())
}

/// The same for the cover of the song that plays, which nothing else asks for again.
pub async fn picture_at_last(wanted: &Picture, size: u32) -> Result<Vec<u8>> {
    for _ in 0..TIMES {
        match picture(wanted, size).await {
            Err(err) if !is_missing(&err) => log::info!("no cover yet: {err:#}"),
            done => return done,
        }
        tokio::time::sleep(AGAIN).await;
    }
    picture(wanted, size).await
}

/// An album's animated cover, as a file.
pub async fn video(id: &str) -> Result<PathBuf> {
    check(id)?;
    let path = folder().join("video").join(format!("{id}.mp4"));
    if tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Ok(path);
    }
    let id = id.replace('-', "/");
    let of = |size: u32| format!("{HOST}/videos/{id}/{size}x{size}.mp4");
    let bytes = match download(&of(1280), 60).await {
        Ok(bytes) => bytes,
        Err(_) => download(&of(640), 60).await?,
    };
    store(&path, &bytes).await?;
    Ok(path)
}

async fn download(url: &str, seconds: u64) -> Result<Vec<u8>> {
    let answer = http()
        .get(url)
        .timeout(Duration::from_secs(seconds))
        .send()
        .await?
        .error_for_status()?;
    let length = answer.content_length().unwrap_or(0);
    ensure!(length as usize <= LARGEST, "too large");
    Ok(answer.bytes().await?.to_vec())
}

/// Writes a file whole or not at all, whoever else is writing it.
pub async fn store(path: &Path, bytes: &[u8]) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = path.parent().context("no folder")?;
    tokio::fs::create_dir_all(folder).await?;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let part = path.with_extension(format!("{}.{n}.part", std::process::id()));
    tokio::fs::write(&part, bytes).await?;
    if let Err(err) = tokio::fs::rename(&part, path).await {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(err.into());
    }
    Ok(())
}

// ---- What `api.rs` asks of Swell's own `covers.rs` ------------------------------------

pub async fn forget_disk_cache() -> Result<()> {
    match tokio::fs::remove_dir_all(folder()).await {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

/// Drops files unused for `max_age`, and the oldest past `max_bytes`.
pub fn prune_disk_cache(max_bytes: u64, max_age: Duration) -> std::io::Result<()> {
    let mut files = Vec::new();
    let mut folders = vec![folder()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                folders.push(entry.path());
            } else {
                let at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((at, meta.len(), entry.path()));
            }
        }
    }
    files.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    let mut kept = 0;
    for (at, length, path) in files {
        let old = at.elapsed().unwrap_or_default() > max_age;
        if old || kept + length > max_bytes {
            let _ = std::fs::remove_file(path);
        } else {
            kept += length;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tidals_addresses_are_asked() {
        for url in [
            "https://images.tidal.com/im/im?w=320",
            "https://tidal.com/x.jpg",
        ] {
            assert!(is_tidals(url), "{url}");
        }
        for url in [
            "http://images.tidal.com/x",
            "https://nottidal.com/x",
            "https://images.tidal.com:8080/x",
            "https://tidal.com.evil.org/x",
            "file:///etc/passwd",
        ] {
            assert!(!is_tidals(url), "{url}");
        }
    }

    #[test]
    fn only_ids_become_file_names() {
        assert!(check("a1b2c3d4-e5f6-4789-abcd-ef0123456789").is_ok());
        for id in [
            "",
            "abc",
            "../../etc/passwd",
            "a1b2c3d4/../x",
            "a1b2c3d4.jpg",
        ] {
            assert!(check(id).is_err(), "{id}");
        }
    }
}

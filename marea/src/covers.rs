//! Pictures and animated covers from TIDAL, kept in the same folder as Swell keeps its own.

use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::sync::Semaphore;

use crate::api;

const HOST: &str = "https://resources.tidal.com";
/// Pictures being fetched at once.
const AT_ONCE: usize = 6;
/// No animated cover is anywhere near this; it is held in memory while it comes.
const LARGEST: usize = 64 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Picture {
    Cover(String),
    Artist(String),
    Playlist(String),
}

impl Picture {
    fn id(&self) -> &str {
        match self {
            Self::Cover(id) | Self::Artist(id) | Self::Playlist(id) => id,
        }
    }

    fn file(&self, size: u32) -> String {
        match self {
            Self::Cover(id) => format!("{size}/{id}.jpg"),
            Self::Artist(id) => format!("artist-{size}/{id}.jpg"),
            Self::Playlist(id) => format!("playlist-{size}/{id}.jpg"),
        }
    }
}

fn folder() -> PathBuf {
    glib::user_cache_dir().join("swell-player").join("covers")
}

fn http() -> &'static reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(api::http_client)
}

/// TIDAL's ids are UUIDs. They become file names, so nothing else passes.
fn check(id: &str) -> Result<()> {
    let fine =
        (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    ensure!(fine, "not an image id");
    Ok(())
}

/// A picture `size` wide: 160, 320, 640, or 1280 for covers.
pub async fn picture(picture: &Picture, size: u32) -> Result<Vec<u8>> {
    static TURN: Semaphore = Semaphore::const_new(AT_ONCE);
    check(picture.id())?;
    let path = folder().join(picture.file(size));
    let _turn = TURN.acquire().await?;
    if let Ok(bytes) = tokio::fs::read(&path).await {
        return Ok(bytes);
    }
    let id = picture.id().replace('-', "/");
    let bytes = download(&format!("{HOST}/images/{id}/{size}x{size}.jpg"), 15).await?;
    ensure!(image::guess_format(&bytes).is_ok(), "not a picture");
    if let Err(err) = store(&path, &bytes).await {
        log::debug!("could not keep a cover: {err:#}");
    }
    Ok(bytes)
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

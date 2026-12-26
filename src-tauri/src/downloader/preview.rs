//! Short-lived original downloads. Only bytes cross the IPC boundary.
use super::{
    AppHandle, Control, DownloadItem, Target, identity, item_identity, resolved_tools, ytdlp,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::Manager;

const RETENTION: Duration = Duration::from_secs(300);
const LIMIT: u64 = 64 * 1024 * 1024;

struct PreviewDir {
    _lock: std::fs::File,
    dir: tempfile::TempDir,
}

impl PreviewDir {
    fn new(root: &Path) -> std::io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("lfmusic-preview-")
            .tempdir_in(root)?;
        let lock = std::fs::File::create_new(dir.path().join(".lfmusic-lock"))?;
        lock.try_lock()?;
        Ok(Self { _lock: lock, dir })
    }
}

// Crashes release the lock but can leave files behind.
pub fn cleanup(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with("lfmusic-preview-")
            || !entry.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let path = entry.path();
        if let Ok(lock) = std::fs::OpenOptions::new()
            .write(true)
            .open(path.join(".lfmusic-lock"))
            && lock.try_lock().is_ok()
        {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

struct Album {
    id: Option<u64>,
    name: String,
    artist: String,
}

impl Album {
    fn new(id: Option<u64>, name: Option<&str>, artist: &str) -> Self {
        Self {
            id,
            name: name.unwrap_or_default().trim().to_lowercase(),
            artist: artist.trim().to_lowercase(),
        }
    }

    fn matches(&self, other: &Self) -> bool {
        match (self.id, other.id) {
            (Some(a), Some(b)) => a == b,
            _ => !self.name.is_empty() && self.name == other.name && self.artist == other.artist,
        }
    }
}

struct Clip {
    _dir: Arc<PreviewDir>,
    file: PathBuf,
    source: String,
    url: String,
    album: Album,
    expires: Option<Instant>,
}

#[derive(Default)]
struct Cache {
    clips: HashMap<String, Clip>,
    pending: HashMap<String, (Arc<Control>, Arc<PreviewDir>)>,
    closed: bool,
}

#[derive(Default)]
pub struct State(Mutex<Cache>);

fn with_cache<T>(app: &AppHandle, f: impl FnOnce(&mut Cache) -> T) -> T {
    let state = app.state::<State>();
    let mut cache = state.0.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut cache)
}

fn bytes(file: &Path) -> Option<Vec<u8>> {
    let size = file.metadata().ok()?.len();
    if size == 0 || size > LIMIT {
        return None;
    }
    std::fs::read(file).ok()
}

#[tauri::command]
pub async fn prepare_preview(
    app: AppHandle,
    token: String,
    artist: String,
    title: String,
    album: Option<String>,
    album_id: Option<u64>,
    duration: Option<u32>,
) -> Result<tauri::ipc::Response, String> {
    if cfg!(target_os = "android") || artist.trim().is_empty() || title.trim().is_empty() {
        return Err("Preview unavailable".into());
    }
    let key = identity(&artist, &title, album.as_deref(), None);
    let control = Arc::new(Control::default());
    let group = Album::new(album_id, album.as_deref(), &artist);
    let dir = Arc::new(PreviewDir::new(&std::env::temp_dir()).map_err(|e| e.to_string())?);
    let path = dir.dir.path().to_owned();
    let existing = with_cache(&app, |cache| {
        if cache.closed || cache.pending.contains_key(&token) {
            return Err("Preview closed");
        }
        if let Some(clip) = cache.clips.get_mut(&key) {
            clip.expires = None;
            return Ok(Some((clip.file.clone(), clip._dir.clone())));
        }
        cache
            .pending
            .insert(token.clone(), (control.clone(), dir.clone()));
        Ok(None)
    })?;
    crate::run_blocking(move || {
        let data = if let Some((file, _hold)) = existing {
            bytes(&file)
        } else {
            let _hold = dir;
            let target = Target {
                title: &title,
                artist: &artist,
                duration_secs: duration.filter(|d| *d > 0),
            };
            let result = resolved_tools(&app)
                .ok()
                .and_then(|tools| ytdlp::preview_original(&tools, &target, &path, &control).ok())
                .and_then(|(file, source, url)| Some((bytes(&file)?, file, source, url)));
            with_cache(&app, |cache| {
                let (_, dir) = cache.pending.remove(&token)?;
                let (data, file, source, url) = result?;
                cache.clips.insert(
                    key,
                    Clip {
                        _dir: dir,
                        file,
                        source,
                        url,
                        album: group,
                        expires: None,
                    },
                );
                Some(data)
            })
        };
        data.map(tauri::ipc::Response::new)
            .ok_or_else(|| "Original unavailable".into())
    })
    .await
}

#[tauri::command]
pub async fn release_preview(app: AppHandle, token: String) {
    let pending = with_cache(&app, |cache| cache.pending.remove(&token));
    if let Some((control, dir)) = pending {
        let _ = tauri::async_runtime::spawn_blocking(move || {
            control.cancel();
            drop(dir);
        })
        .await;
    }
}

#[tauri::command]
pub fn preview_playing(
    app: AppHandle,
    artist: String,
    album: Option<String>,
    album_id: Option<u64>,
    title: String,
) {
    let group = Album::new(album_id, album.as_deref(), &artist);
    let key = identity(&artist, &title, album.as_deref(), None);
    if !with_cache(&app, |cache| cache.switch(&group, &key, Instant::now())) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(RETENTION).await;
        loop {
            let retry = super::with(&app, |queue| {
                let reserved = queue
                    .items
                    .iter()
                    .filter(|job| job.stage == super::Stage::Queued || job.stage.is_active())
                    .map(item_identity)
                    .collect::<HashSet<_>>();
                with_cache(&app, |cache| cache.expire(Instant::now(), &reserved))
            });
            if !retry {
                break;
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });
}

impl Cache {
    fn switch(&mut self, group: &Album, key: &str, now: Instant) -> bool {
        let mut scheduled = false;
        for (id, clip) in &mut self.clips {
            if id == key || clip.album.matches(group) {
                clip.expires = None;
            } else if clip.expires.is_none() {
                clip.expires = Some(now + RETENTION);
                scheduled = true;
            }
        }
        scheduled
    }

    fn expire(&mut self, now: Instant, reserved: &HashSet<String>) -> bool {
        let mut retry = false;
        self.clips.retain(|key, clip| {
            if clip.expires.is_none_or(|deadline| deadline > now) {
                return true;
            }
            let keep = reserved.contains(key);
            retry |= keep;
            keep
        });
        retry
    }

    fn shutdown(&mut self) -> HashMap<String, (Arc<Control>, Arc<PreviewDir>)> {
        self.closed = true;
        self.clips.clear();
        std::mem::take(&mut self.pending)
    }
}

pub(super) fn copy_for_import(
    app: &AppHandle,
    job: &DownloadItem,
    dir: &Path,
) -> Option<(PathBuf, String, String)> {
    let (file, source, url, _hold) = with_cache(app, |cache| {
        let clip = cache.clips.get(&item_identity(job))?;
        Some((clip.file.clone(), clip.source.clone(), clip.url.clone(), clip._dir.clone()))
    })?;
    let target = dir.join(file.file_name()?);
    std::fs::copy(file, &target).ok()?;
    Some((target, source, url))
}

pub(super) fn imported(app: &AppHandle, job: &DownloadItem) {
    with_cache(app, |cache| cache.clips.remove(&item_identity(job)));
}

pub(super) fn shutdown(app: &AppHandle) {
    let pending = with_cache(app, Cache::shutdown);
    for (_, (control, _dir)) in pending {
        control.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(cache: &mut Cache, key: &str, id: u64) -> PathBuf {
        let dir = Arc::new(PreviewDir::new(&std::env::temp_dir()).unwrap());
        let file = dir.dir.path().join("original.wav");
        std::fs::write(&file, b"fixture").unwrap();
        cache.clips.insert(
            key.into(),
            Clip {
                _dir: dir,
                file: file.clone(),
                album: Album::new(Some(id), Some("Album"), "Artist"),
                expires: None,
                source: "YouTube".into(),
                url: String::new(),
            },
        );
        file
    }

    #[test]
    fn album_return_cancels_expiry_and_queued_files_survive() {
        let mut cache = Cache::default();
        let first = add(&mut cache, "one", 1);
        let second = add(&mut cache, "two", 1);
        let same = Album::new(Some(1), Some("Album"), "Guest");
        let other = Album::new(Some(2), Some("Album"), "Artist");
        let now = Instant::now();
        let empty = HashSet::new();
        assert!(!cache.switch(&same, "two", now));
        assert!(cache.switch(&other, "three", now));
        cache.switch(&Album::new(None, Some(" album "), "artist"), "local", now);
        cache.expire(now + RETENTION, &empty);
        assert!(first.exists() && second.exists());
        let start = now + RETENTION;
        assert!(cache.switch(&other, "three", start));
        cache.expire(start + Duration::from_secs(299), &empty);
        assert!(first.exists() && second.exists());
        assert!(cache.expire(start + RETENTION, &HashSet::from(["two".into()])));
        assert!(!first.exists() && second.exists());
        assert!(!cache.expire(start + RETENTION, &empty));
        assert!(!second.exists());
    }

    #[test]
    fn shutdown_cleans_active_and_pending_files() {
        let mut cache = Cache::default();
        let file = add(&mut cache, "active", 1);
        let loading = Arc::new(PreviewDir::new(&std::env::temp_dir()).unwrap());
        let partial = loading.dir.path().join("partial");
        std::fs::write(&partial, b"fixture").unwrap();
        cache
            .pending
            .insert("pending".into(), (Arc::default(), loading));
        drop(cache.shutdown());
        assert!(!file.exists() && !partial.exists());
    }

    #[test]
    fn startup_only_removes_abandoned_previews() {
        let root = tempfile::tempdir().unwrap();
        let live = PreviewDir::new(root.path()).unwrap();
        let stale = PreviewDir::new(root.path()).unwrap();
        let path = stale.dir.keep();
        drop(stale._lock);
        let unrelated = root.path().join("lfmusic-preview-other");
        std::fs::create_dir(&unrelated).unwrap();
        cleanup(root.path());
        assert!(live.dir.path().exists() && unrelated.exists() && !path.exists());
    }
}

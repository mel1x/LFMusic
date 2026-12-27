mod audio_features;
mod audio_player;
mod catalog_search;
mod covers;
mod desktop_entry;
mod discord_rpc;
mod downloader;
mod enhance;
mod external;
mod fx;
mod json_store;
mod library;
mod mpris;
mod pins;
mod player_state;
mod recap;
mod settings;
mod snippets;
mod spectrum;
#[cfg(windows)]
mod smtc;
pub mod statistics;
mod taskbar;
mod thumbnails;
mod track_covers;
mod updater;
mod util;
mod window_state;

use audio_player::{AudioPlayer, EqSettings, PlayerStatus, SinkEndSignal, TrackMetadata};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use library::{AudioFeatureProgressEmitter, FolderInfo, GenreCount, MusicLibrary, PlaylistInfo};
use player_state::SavedPlayerState;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::{Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};

#[derive(Clone, serde::Serialize)]
struct ScanProgress {
    current: usize,
    total: usize,
    percent: f64,
}

#[derive(Clone, serde::Serialize)]
struct AudioFeatureProgress {
    current: usize,
    total: usize,
    percent: f64,
    active: bool,
    /// Current phase: "analysis" | "external" | "download" | "done" - frontend picks progress text
    /// by this.
    phase: &'static str,
}

const SCAN_PROGRESS_EMIT_MS: u64 = 120;
const AUDIO_FEATURE_PROGRESS_EMIT_MS: u64 = 250;

fn emit_scan_progress(app: &tauri::AppHandle, current: usize, total: usize) {
    let percent = if total > 0 {
        (current as f64 / total as f64) * 100.0
    } else {
        100.0
    };
    let _ = app.emit(
        "scan_progress",
        ScanProgress {
            current,
            total,
            percent,
        },
    );
}

fn scan_progress_emitter(app: tauri::AppHandle) -> impl Fn(usize, usize) + Send + Sync {
    let started = Instant::now();
    let last_emit_ms = Arc::new(AtomicU64::new(0));

    move |current, total| {
        let done = total == 0 || current >= total;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let last = last_emit_ms.load(Ordering::Relaxed);
        if !done && elapsed_ms.saturating_sub(last) < SCAN_PROGRESS_EMIT_MS {
            return;
        }

        if done
            || last_emit_ms
                .compare_exchange(last, elapsed_ms, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            emit_scan_progress(&app, current, total);
        }
    }
}

fn emit_audio_feature_progress(
    app: &tauri::AppHandle,
    current: usize,
    total: usize,
    percent: f64,
    phase: &'static str,
) {
    let active = total > 0 && current < total;
    let _ = app.emit(
        "audio_feature_progress",
        AudioFeatureProgress {
            current,
            total,
            percent,
            active,
            phase,
        },
    );
}

#[derive(Clone, Copy)]
struct PrepCounts {
    f_done: usize,
    f_total: usize,
    e_done: usize,
    e_total: usize,
    credits_done: usize,
    credits_total: usize,
    d_done: usize,
    d_total: usize,
    d_frac: f64,
}

static PREP_COUNTS: Mutex<PrepCounts> = Mutex::new(PrepCounts {
    f_done: 0,
    f_total: 0,
    e_done: 0,
    e_total: 0,
    credits_done: 0,
    credits_total: 0,
    d_done: 0,
    d_total: 0,
    d_frac: 0.0,
});
static PREP_LAST_EMIT_MS: AtomicU64 = AtomicU64::new(0);

fn prep_clock() -> &'static Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now)
}

/// Apply a mutation to the counters and (throttled) emit combined progress.
fn report_prep_progress(app: &tauri::AppHandle, mutate: impl FnOnce(&mut PrepCounts)) {
    let (current, total, percent, force_done, phase) = {
        let mut p = PREP_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
        mutate(&mut p);

        // Keep track counts separate from artwork, analysis and downloads.
        let credits = p.credits_total > 0 && (p.credits_done < p.credits_total
            || p.f_total + p.e_total + p.d_total == 0);
        let (current, total, fraction) = if credits {
            (p.credits_done, p.credits_total, 0.0)
        } else {
            (p.f_done + p.e_done + p.d_done, p.f_total + p.e_total + p.d_total, p.d_frac)
        };
        let done = total == 0 || current >= total;
        let phase = if credits {
            "credits"
        } else if p.e_total > 0 && p.e_done < p.e_total {
            "external"
        } else if p.f_total > 0 && p.f_done < p.f_total {
            "analysis"
        } else if p.d_total > 0 && p.d_done < p.d_total {
            "download"
        } else {
            "done"
        };
        let percent = if total > 0 {
            ((current as f64 + fraction) / total as f64 * 100.0).clamp(0.0, 100.0)
        } else {
            100.0
        };

        // Each phase clears its own counters when it reaches 100%: a finished phase must not stay
        // in the combined total.
        if p.credits_done >= p.credits_total {
            p.credits_done = 0;
            p.credits_total = 0;
        }
        if p.f_total > 0 && p.f_done >= p.f_total {
            p.f_total = 0;
            p.f_done = 0;
        }
        if p.e_total > 0 && p.e_done >= p.e_total {
            p.e_total = 0;
            p.e_done = 0;
        }
        if p.d_total > 0 && p.d_done >= p.d_total {
            p.d_total = 0;
            p.d_done = 0;
            p.d_frac = 0.0;
        }

        (current, total, percent, done || (credits && current == 0), phase)
    };

    let elapsed_ms = prep_clock().elapsed().as_millis() as u64;
    let last = PREP_LAST_EMIT_MS.load(Ordering::Relaxed);
    if !force_done && elapsed_ms.saturating_sub(last) < AUDIO_FEATURE_PROGRESS_EMIT_MS {
        return;
    }
    if force_done
        || PREP_LAST_EMIT_MS
            .compare_exchange(last, elapsed_ms, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    {
        emit_audio_feature_progress(app, current, total, percent, phase);
    }
}

fn audio_feature_progress_emitter(app: tauri::AppHandle) -> AudioFeatureProgressEmitter {
    Arc::new(move |current, total| {
        report_prep_progress(&app, |p| {
            p.f_total = total;
            p.f_done = current.min(total);
        });
    })
}

fn report_credits_progress(app: &tauri::AppHandle, done: usize, total: usize) {
    report_prep_progress(app, |p| {
        p.credits_total = total;
        p.credits_done = done.min(total);
    });
}

fn report_external_progress(app: &tauri::AppHandle, done: usize, total: usize) {
    report_prep_progress(app, |p| {
        p.e_total = total;
        p.e_done = done.min(total);
    });
}

/// Called by the download manager; shown as the last phase after analysis/external.
pub(crate) fn report_download_progress(app: &tauri::AppHandle, done: usize, total: usize) {
    report_prep_progress(app, |p| {
        p.d_total = total;
        p.d_done = done.min(total);
        p.d_frac = 0.0;
    });
}

pub(crate) fn report_download_progress_frac(
    app: &tauri::AppHandle,
    done: usize,
    total: usize,
    frac: f64,
) {
    report_prep_progress(app, |p| {
        p.d_total = total;
        p.d_done = done.min(total);
        p.d_frac = frac.clamp(0.0, total.saturating_sub(done) as f64);
    });
}

pub struct PlayerState(pub RwLock<AudioPlayer>);
pub struct LibraryState(pub Mutex<MusicLibrary>);
pub struct SettingsState(pub Mutex<(settings::AppSettings, PathBuf)>);

fn lock_err(e: impl std::fmt::Display) -> String {
    format!("Lock error: {}", e)
}

impl PlayerState {
    fn read(&self) -> Result<RwLockReadGuard<'_, AudioPlayer>, String> {
        self.0.read().map_err(lock_err)
    }
    fn write(&self) -> Result<RwLockWriteGuard<'_, AudioPlayer>, String> {
        self.0.write().map_err(lock_err)
    }
}

impl LibraryState {
    fn lock(&self) -> Result<MutexGuard<'_, MusicLibrary>, String> {
        self.0.lock().map_err(lock_err)
    }
}

impl SettingsState {
    fn lock(&self) -> Result<MutexGuard<'_, (settings::AppSettings, PathBuf)>, String> {
        self.0.lock().map_err(lock_err)
    }
    fn data_dir(&self) -> Result<PathBuf, String> {
        Ok(self.lock()?.1.clone())
    }
}

/// Runs blocking work off the async runtime, flattening the join error.
async fn run_blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("Task error: {}", e))?
}

fn apply_accent_color(
    library: &State<LibraryState>,
    file_path: &str,
    metadata: &mut TrackMetadata,
) {
    let lib = match library.0.lock() {
        Ok(guard) => guard,
        Err(_) => return,
    };

    if let Some(t) = lib.get_track(file_path) {
        if let Some(ref title) = t.title {
            metadata.title = Some(title.clone());
        }
        if let Some(ref artist) = t.artist {
            metadata.artist = Some(artist.clone());
        }
        metadata.bpm = t.bpm;
        metadata.loudness = t.loudness;
        metadata.energy = t.energy;
        metadata.danceability = t.danceability;
        metadata.spectral_centroid = t.spectral_centroid;
        metadata.key = t.key.clone();
        metadata.audio_fingerprint = t.audio_fingerprint.clone();
        if let Some(sig) = lib.get_override_cover_sig(file_path) {
            metadata.cover_art = Some(thumbnails::cover_protocol_url(file_path, &sig));
        }
    }

    match lib.get_accent_color(file_path) {
        Some(cached) => {
            metadata.accent_color = Some(cached);
        }
        None => {
            if let Some(ref color) = metadata.accent_color {
                let _ = lib.set_accent_color(file_path, color);
            }
        }
    }
}

#[tauri::command(async)]
fn player_play(
    state: State<PlayerState>,
    library: State<LibraryState>,
    file_path: String,
) -> Result<TrackMetadata, String> {
    let metadata = AudioPlayer::get_metadata(&file_path)?;
    let mut player = state.write()?;
    let mut metadata = player.play_preloaded(&file_path, metadata)?;
    drop(player);
    apply_accent_color(&library, &file_path, &mut metadata);
    Ok(metadata)
}

#[tauri::command]
async fn playlist_mix_waveform(file_path: String, duration: f64) -> Result<tauri::ipc::Response, String> {
    run_blocking(move || audio_player::track_waveform(&file_path, duration).map(tauri::ipc::Response::new)).await
}

#[tauri::command]
async fn playlist_mix_preview(region: audio_player::PreviewRegion) -> Result<tauri::ipc::Response, String> {
    run_blocking(move || audio_player::render_mix_preview(region).map(tauri::ipc::Response::new)).await
}

#[tauri::command(async)]
fn player_play_crossfade(
    state: State<PlayerState>,
    library: State<LibraryState>,
    file_path: String,
    crossfade_secs: f64,
    mix_profile: Option<audio_player::MixProfile>,
    position_secs: Option<f64>,
) -> Result<TrackMetadata, String> {
    let metadata = AudioPlayer::get_metadata(&file_path)?;
    let mut player = state.write()?;
    let mut metadata = player.play_crossfade_preloaded(&file_path, crossfade_secs, mix_profile, position_secs.unwrap_or(0.0), metadata)?;
    drop(player);
    apply_accent_color(&library, &file_path, &mut metadata);
    Ok(metadata)
}

#[tauri::command(async)]
fn player_play_paused(
    state: State<PlayerState>,
    library: State<LibraryState>,
    file_path: String,
    position_secs: f64,
) -> Result<TrackMetadata, String> {
    let metadata = AudioPlayer::get_metadata(&file_path)?;
    let mut player = state.write()?;
    let mut metadata = player.play_paused_preloaded(&file_path, position_secs, metadata)?;
    drop(player);
    apply_accent_color(&library, &file_path, &mut metadata);
    Ok(metadata)
}

#[tauri::command]
fn player_pause(state: State<PlayerState>) -> Result<(), String> {
    let mut player = state.write()?;
    player.pause();
    Ok(())
}

#[tauri::command]
fn player_resume(state: State<PlayerState>) -> Result<(), String> {
    let mut player = state.write()?;
    player.resume();
    Ok(())
}

#[tauri::command]
fn player_stop(state: State<PlayerState>) -> Result<(), String> {
    let mut player = state.write()?;
    player.stop();
    Ok(())
}

#[tauri::command]
fn player_set_volume(state: State<PlayerState>, volume: f32) -> Result<(), String> {
    let mut player = state.write()?;
    player.set_volume(volume);
    Ok(())
}

#[tauri::command]
fn player_seek(state: State<PlayerState>, position_secs: f64) -> Result<(), String> {
    let mut player = state.write()?;
    player.seek(position_secs)
}

#[tauri::command]
fn player_seek_crossfade(
    state: State<PlayerState>,
    position_secs: f64,
    crossfade_secs: f64,
) -> Result<(), String> {
    let mut player = state.write()?;
    player.seek_crossfade(position_secs, crossfade_secs)
}

/// Lyrics from a sidecar next to the track (`song.lrc`, then `song.txt`).
#[tauri::command(async)]
fn get_track_lyrics(file_path: String) -> Option<String> {
    let path = std::path::Path::new(&file_path);
    let stem = path.file_stem()?.to_str()?;
    let dir = path.parent()?;
    let mut found: Vec<(usize, std::path::PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let p = entry.path();
            if p.file_stem()?.to_str()? != stem {
                return None;
            }
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            let rank = ["lrc", "txt"].iter().position(|e| *e == ext)?;
            Some((rank, p))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().find_map(|(_, p)| {
        let bytes = std::fs::read(p).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_start_matches('\u{feff}').trim();
        (!text.is_empty()).then(|| text.to_string())
    })
}

// Polled reads take a shared lock first and escalate to a write lock only when the sink ended.
#[tauri::command(async)]
fn player_get_status(state: State<PlayerState>) -> Result<PlayerStatus, String> {
    {
        let player = state.read()?;
        if !player.needs_finish_poll() {
            return Ok(player.get_status_readonly());
        }
    }
    let mut player = state.write()?;
    Ok(player.get_status())
}

/// Spectrum bars (0..1) for the visualizer; polled by the frontend on rAF frames.
#[tauri::command(async)]
fn player_get_spectrum(state: State<PlayerState>, bars: usize) -> Result<Vec<f32>, String> {
    let player = state.read()?;
    Ok(player.spectrum_bars(bars))
}

/// Frontend toggles this with visualizer visibility to skip unnecessary FFT work when hidden.
#[tauri::command]
fn player_set_spectrum_enabled(state: State<PlayerState>, enabled: bool) -> Result<(), String> {
    let player = state.read()?;
    player.set_spectrum_enabled(enabled);
    Ok(())
}

#[tauri::command(async)]
fn get_track_metadata(
    library: State<LibraryState>,
    file_path: String,
) -> Result<TrackMetadata, String> {
    let mut metadata = AudioPlayer::get_metadata(&file_path)?;
    apply_accent_color(&library, &file_path, &mut metadata);
    Ok(metadata)
}

#[tauri::command(async)]
fn get_cover_art(
    library: State<LibraryState>,
    file_path: String,
) -> Result<Option<String>, String> {
    let lib = library.lock()?;
    Ok(thumbnails::cover_url(&lib, &file_path))
}

#[tauri::command(async)]
fn get_original_cover_art(file_path: String) -> Result<Option<String>, String> {
    Ok(AudioPlayer::extract_cover_art(&file_path))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct OriginalTrack {
    title: Option<String>,
    artist: Option<String>,
    cover_art: Option<String>,
    has_override_cover: bool,
}

#[tauri::command(async)]
fn get_original_track(
    library: State<LibraryState>,
    file_path: String,
) -> Result<OriginalTrack, String> {
    let metadata = AudioPlayer::get_metadata(&file_path)?;
    let has_override_cover = library
        .0
        .lock()
        .map(|lib| lib.has_override_cover(&file_path))
        .unwrap_or(false);
    Ok(OriginalTrack {
        title: metadata.title,
        artist: metadata.artist,
        cover_art: metadata.cover_art,
        has_override_cover,
    })
}

// Commands that take the library lock are `(async)`: a sync command runs on the main thread and
// would freeze the window while a rescan holds the lock.

#[tauri::command(async)]
fn library_get_folders(state: State<LibraryState>) -> Result<Vec<FolderInfo>, String> {
    let library = state.lock()?;
    Ok(library.get_folders())
}

#[tauri::command]
async fn library_add_folder(app: tauri::AppHandle, folder_path: String) -> Result<(), String> {
    run_blocking(move || {
        let separators = settings::get_artist_separators(&app.state::<SettingsState>());
        MusicLibrary::add_folder_unlocked(
            &app.state::<LibraryState>().0,
            folder_path,
            &separators,
            Some(audio_feature_progress_emitter(app.clone())),
            scan_progress_emitter(app.clone()),
        )?;
        external::credits::start(&app, false)
    })
    .await
}

fn android_music_folder_candidates() -> Vec<String> {
    let mut seen = HashSet::new();
    let mut folders = Vec::new();
    for candidate in [
        "/storage/emulated/0/Music",
        "/storage/emulated/0/Download",
        "/storage/emulated/0/Downloads",
        "/storage/emulated/0/Podcasts",
        "/storage/emulated/0/Audio",
        "/storage/emulated/0/Sounds",
        "/storage/emulated/0/Recordings",
        "/sdcard/Music",
        "/sdcard/Download",
        "/sdcard/Downloads",
        "/sdcard/Podcasts",
        "/sdcard/Audio",
        "/sdcard/Sounds",
        "/sdcard/Recordings",
    ] {
        let path = PathBuf::from(candidate);
        if !path.is_dir() {
            continue;
        }

        let key = std::fs::canonicalize(&path)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        if seen.insert(key) {
            folders.push(candidate.to_string());
        }
    }
    folders
}

#[tauri::command]
async fn library_add_android_music_folders(app: tauri::AppHandle) -> Result<(), String> {
    run_blocking(move || {
        let candidates = android_music_folder_candidates();
        if candidates.is_empty() {
            return Err("Не удалось найти стандартные папки с аудио. Разрешите доступ к аудио и проверьте, что на устройстве есть музыкальные файлы.".to_string());
        }

        let separators = settings::get_artist_separators(&app.state::<SettingsState>());
        let state = app.state::<LibraryState>();
        let mut added = 0usize;
        let mut last_error: Option<String> = None;

        for folder_path in candidates {
            match MusicLibrary::add_folder_unlocked(
                &state.0,
                folder_path,
                &separators,
                Some(audio_feature_progress_emitter(app.clone())),
                scan_progress_emitter(app.clone()),
            ) {
                Ok(_) => {
                    added += 1;
                }
                Err(e) => {
                    last_error = Some(e);
                }
            }
        }

        if added == 0 {
            return Err(last_error.unwrap_or_else(|| "Не удалось просканировать стандартные папки с аудио.".to_string()));
        }

        Ok(())
    })
    .await
}

#[tauri::command(async)]
fn library_remove_folder(
    app: tauri::AppHandle,
    library_state: State<LibraryState>,
    settings_state: State<SettingsState>,
    folder_path: String,
) -> Result<(), String> {
    let separators = settings::get_artist_separators(&settings_state);
    let mut library = library_state
        .lock()?;
    library.remove_folder(
        folder_path,
        &separators,
        Some(audio_feature_progress_emitter(app)),
    )
}

#[tauri::command(async)]
fn library_get_catalog_paths(
    state: State<LibraryState>,
    genre: Option<String>,
    search: Option<String>,
) -> Result<Vec<String>, String> {
    let library = state.lock()?;
    Ok(library.get_catalog_paths(genre.as_deref(), search.as_deref()))
}

#[tauri::command(async)]
fn library_get_tracks_by_paths(
    state: State<LibraryState>,
    paths: Vec<String>,
) -> Result<Vec<TrackMetadata>, String> {
    let library = state.lock()?;
    Ok(library.get_tracks_by_paths(&paths))
}

#[tauri::command(async)]
fn library_list_genres(state: State<LibraryState>) -> Result<Vec<GenreCount>, String> {
    let library = state.lock()?;
    Ok(library.list_genres())
}

/// Ranked catalog search: exact -> fuzzy -> layout-swap -> format keyword.
#[tauri::command(async)]
fn library_search(
    state: State<LibraryState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<TrackMetadata>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let library = state.lock()?;
    Ok(library.search_tracks(q, limit))
}

#[tauri::command(async)]
fn library_resume_audio_features(
    app: tauri::AppHandle,
    state: State<LibraryState>,
) -> Result<usize, String> {
    let library = state.lock()?;
    library.resume_pending_audio_feature_analysis(Some(audio_feature_progress_emitter(app)))
}

#[tauri::command(async)]
fn library_audio_features_status(
    state: State<LibraryState>,
) -> Result<AudioFeatureProgress, String> {
    let library = state.lock()?;
    let (current, total, active) = library.audio_feature_status()?;
    let percent = if total > 0 {
        (current as f64 / total as f64) * 100.0
    } else {
        100.0
    };
    Ok(AudioFeatureProgress {
        current,
        total,
        percent,
        active,
        phase: if active { "analysis" } else { "done" },
    })
}

#[tauri::command(async)]
fn library_move_track_to_top(file_path: String, state: State<LibraryState>) -> Result<(), String> {
    let library = state.lock()?;
    library.move_track_to_top(&file_path)
}

#[tauri::command(async)]
fn library_cleanup(state: State<LibraryState>) -> Result<usize, String> {
    let mut library = state.lock()?;
    library.cleanup_missing_tracks()
}

#[tauri::command]
async fn library_rescan(app: tauri::AppHandle) -> Result<bool, String> {
    run_blocking(move || {
        let separators = settings::get_artist_separators(&app.state::<SettingsState>());
        let changed = MusicLibrary::rescan_all_unlocked(
            &app.state::<LibraryState>().0,
            &separators,
            Some(audio_feature_progress_emitter(app.clone())),
            scan_progress_emitter(app.clone()),
        )?;
        external::credits::start(&app, false)?;
        Ok(changed)
    })
    .await
}

/// Rebuild artist playlists (call after changing artist separators).
#[tauri::command(async)]
fn library_rebuild_artists(
    library_state: State<LibraryState>,
    settings_state: State<SettingsState>,
) -> Result<(), String> {
    let separators = settings::get_artist_separators(&settings_state);
    let mut library = library_state
        .lock()?;
    library.rebuild_artist_playlists(&separators)
}

#[tauri::command(async)]
fn playlist_get_all(state: State<LibraryState>) -> Result<Vec<PlaylistInfo>, String> {
    let library = state.lock()?;
    Ok(library.get_playlists())
}

#[tauri::command(async)]
fn playlist_get_tracks(
    state: State<LibraryState>,
    playlist_id: i64,
) -> Result<Vec<TrackMetadata>, String> {
    let library = state.lock()?;
    Ok(library.get_playlist_tracks(playlist_id))
}

#[tauri::command(async)]
fn playlist_create(state: State<LibraryState>, name: String) -> Result<PlaylistInfo, String> {
    let mut library = state.lock()?;
    library.create_playlist(name)
}

#[tauri::command(async)]
fn playlist_rename(
    state: State<LibraryState>,
    playlist_id: i64,
    name: String,
) -> Result<(), String> {
    let library = state.lock()?;
    library.rename_playlist(playlist_id, name)
}

#[tauri::command(async)]
fn playlist_delete(state: State<LibraryState>, playlist_id: i64) -> Result<(), String> {
    let mut library = state.lock()?;
    library.delete_playlist(playlist_id)
}

#[tauri::command(async)]
fn playlist_add_track(
    state: State<LibraryState>,
    playlist_id: i64,
    file_path: String,
    prepend: Option<bool>,
) -> Result<bool, String> {
    let library = state.lock()?;
    library.add_track_to_playlist(playlist_id, &file_path, prepend.unwrap_or(false))
}

#[tauri::command(async)]
fn playlist_remove_track(
    state: State<LibraryState>,
    playlist_id: i64,
    file_path: String,
) -> Result<bool, String> {
    let library = state.lock()?;
    library.remove_track_from_playlist(playlist_id, &file_path)
}

#[tauri::command(async)]
fn playlist_move_track_to_top(
    state: State<LibraryState>,
    playlist_id: i64,
    file_path: String,
) -> Result<(), String> {
    let library = state.lock()?;
    library.move_playlist_track_to_top(playlist_id, &file_path)
}

#[tauri::command(async)]
fn playlist_get_ids_for_track(
    state: State<LibraryState>,
    file_path: String,
) -> Result<Vec<i64>, String> {
    let library = state.lock()?;
    Ok(library.get_user_playlist_ids_for_track(&file_path))
}

#[tauri::command(async)]
fn playlist_get_track_paths(
    state: State<LibraryState>,
    playlist_id: i64,
) -> Result<Vec<String>, String> {
    let library = state.lock()?;
    Ok(library.get_playlist_track_paths(playlist_id))
}

#[tauri::command(async)]
fn album_get_track_order(
    state: State<LibraryState>,
    album_name: String,
) -> Result<Option<Vec<String>>, String> {
    let library = state.lock()?;
    library.get_album_track_order(&album_name)
}

#[tauri::command(async)]
fn album_set_track_order(
    state: State<LibraryState>,
    album_name: String,
    track_paths: Vec<String>,
) -> Result<(), String> {
    let library = state.lock()?;
    library.set_album_track_order(&album_name, &track_paths)
}

#[tauri::command]
async fn external_album_layout(
    app: tauri::AppHandle,
    album_name: String,
    refresh: bool,
) -> Result<external::AlbumLayout, String> {
    run_blocking(move || run_album_layout(&app, &album_name, refresh)).await
}

/// Sync core of external_album_layout; the library lock is not held during the network request.
fn run_album_layout(
    app: &tauri::AppHandle,
    album_name: &str,
    refresh: bool,
) -> Result<external::AlbumLayout, String> {
    let state = app.state::<LibraryState>();

    let none_layout = || external::AlbumLayout {
        status: "none".into(),
        source: None,
        entries: Vec::new(),
    };

    let now = util::unix_secs();

    let (local, query_artist, album_key, decision) = {
        let library = state.lock()?;
        let local = library.get_album_local_tracks(album_name);
        if local.is_empty() {
            return Ok(none_layout());
        }

        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (_, _, artist) in &local {
            if !artist.is_empty() {
                *counts.entry(artist.clone()).or_default() += 1;
            }
        }
        let query_artist = counts
            .into_iter()
            .max_by_key(|(_, c)| *c)
            .map(|(a, _)| a)
            .unwrap_or_default();

        let album_key = external::album_cache_key(album_name, &query_artist);

        let decision: (u8, Vec<external::ExternalTrack>, Option<String>) =
            match library.get_external_album(&album_key) {
                Some((src, status, _, tracks)) if !refresh && status == "ok" => (0, tracks, src),
                Some((_, status, _, _)) if !refresh && status == "none" => (2, Vec::new(), None),
                _ => (1, Vec::new(), None),
            };
        (local, query_artist, album_key, decision)
    };

    let (mode, cached_tracks, cached_source) = decision;
    if mode == 2 {
        return Ok(none_layout());
    }

    let local_for_match: Vec<(String, String)> =
        local.into_iter().map(|(p, t, _)| (p, t)).collect();

    if mode == 0 {
        if cached_tracks.is_empty() {
            return Ok(none_layout());
        }
        let entries = external::build_layout(&cached_tracks, &local_for_match);
        return Ok(external::AlbumLayout {
            status: "ok".into(),
            source: cached_source,
            entries,
        });
    }

    let fetched = external::fetch_album_tracklist(&query_artist, album_name);

    let library = state.lock()?;
    match fetched {
        external::FetchOutcome::Found(album) if !album.tracks.is_empty() => {
            let _ = library.set_external_album(
                &album_key,
                Some(&album.source),
                "ok",
                &album.tracks,
                now,
            );
            let entries = external::build_layout(&album.tracks, &local_for_match);
            Ok(external::AlbumLayout {
                status: "ok".into(),
                source: Some(album.source),
                entries,
            })
        }
        external::FetchOutcome::Found(_) | external::FetchOutcome::NotFound => {
            let _ = library.set_external_album(&album_key, None, "none", &[], now);
            Ok(none_layout())
        }
        // Transient error: do not cache "none", or the album would never get its external order.
        external::FetchOutcome::TemporaryError => Ok(none_layout()),
    }
}

#[tauri::command]
async fn external_artist_image(
    app: tauri::AppHandle,
    artist_name: String,
    refresh: bool,
) -> Result<external::ArtistImageResult, String> {
    run_blocking(move || {
        let dir = app.state::<SettingsState>().data_dir()?;
        Ok(external::get_or_fetch_artist_image(&dir, &artist_name, refresh))
    })
    .await
}

#[tauri::command]
async fn external_track_cover(
    app: tauri::AppHandle,
    artist: String,
    album: String,
    title: String,
    refresh: bool,
) -> Result<external::ArtistImageResult, String> {
    run_blocking(move || {
        let dir = app.state::<SettingsState>().data_dir()?;
        Ok(external::get_or_fetch_track_cover(&dir, &artist, &album, &title, refresh))
    })
    .await
}

/// Loads all already-cached artist images for fast render on startup (no network).
#[tauri::command]
async fn external_load_cached_artist_images(
    app: tauri::AppHandle,
) -> Result<Vec<external::CachedArtistImage>, String> {
    run_blocking(move || {
        let dir = app.state::<SettingsState>().data_dir()?;
        Ok(external::load_cached_artist_images(&dir))
    })
    .await
}

/// Bumped on every call so a new prep pass cancels any in-flight one (e.g. on settings toggle).
static EXTERNAL_PREP_GENERATION: AtomicU64 = AtomicU64::new(0);

fn external_prep_current(generation: u64) -> bool {
    EXTERNAL_PREP_GENERATION.load(Ordering::SeqCst) == generation
}

/// (Re)starts the background prep pass for enabled sources; settled entries are skipped.
#[tauri::command]
fn external_prepare(app: tauri::AppHandle) -> Result<(), String> {
    // External sources are desktop-only.
    if cfg!(target_os = "android") {
        return Ok(());
    }

    external::credits::start(&app, true)?;
    let generation = EXTERNAL_PREP_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;

    let (dir, covers_on, avatars_on, albums_on) = {
        let state = app.state::<SettingsState>();
        let s = state.lock()?;
        (
            s.1.clone(),
            settings::option_bool(&s.0, "external_track_covers", false),
            settings::option_bool(&s.0, "external_artist_avatars", false),
            settings::option_bool(&s.0, "external_album_order", false)
                || settings::option_bool(&s.0, "external_supplement_missing", false),
        )
    };

    report_external_progress(&app, 0, 0);

    if !covers_on && !avatars_on && !albums_on {
        return Ok(());
    }

    let _ = std::thread::Builder::new()
        .name("external-prepare".into())
        .spawn(move || {
            run_external_preparation(app, dir, covers_on, avatars_on, albums_on, generation)
        });
    Ok(())
}

/// Tracks sharing one cover cache key (usually one album).
struct CoverGroup {
    artist: String,
    album: String,
    title: String,
    paths: Vec<String>,
}

/// One unit of work for the prep worker pool.
enum PrepTask {
    Artist(String),
    Cover(CoverGroup),
    Album(String),
}

/// Hosts are rate-limited separately, so parallel workers multiply throughput.
const EXTERNAL_PREP_CONCURRENCY: usize = 6;

/// Pulls tasks from a shared cursor until exhausted or the pass is cancelled (generation changed).
#[allow(clippy::too_many_arguments)]
fn external_prep_worker(
    app: tauri::AppHandle,
    tasks: Arc<Vec<PrepTask>>,
    cursor: Arc<AtomicUsize>,
    done: Arc<AtomicUsize>,
    none_keys: Arc<Mutex<Vec<String>>>,
    override_paths: Arc<HashSet<String>>,
    cover_present_paths: Arc<HashSet<String>>,
    dir: Arc<PathBuf>,
    total: usize,
    generation: u64,
) {
    loop {
        if !external_prep_current(generation) {
            return;
        }
        let idx = cursor.fetch_add(1, Ordering::SeqCst);
        if idx >= tasks.len() {
            return;
        }
        match &tasks[idx] {
            PrepTask::Artist(name) => {
                let _ = external::get_or_fetch_artist_image(&dir, name, false);
            }
            PrepTask::Cover(g) => {
                let needs_external = g
                    .paths
                    .iter()
                    .any(|p| !override_paths.contains(p) && !cover_present_paths.contains(p));
                if needs_external {
                    let _ =
                        external::get_or_fetch_track_cover(&dir, &g.artist, &g.album, &g.title, false);
                } else {
                    none_keys
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(external::track_cover_key(&g.artist, &g.album, &g.title));
                }
            }
            PrepTask::Album(name) => {
                let _ = run_album_layout(&app, name, false);
            }
        }
        let d = done.fetch_add(1, Ordering::SeqCst) + 1;
        report_external_progress(&app, d, total);
    }
}

fn run_external_preparation(
    app: tauri::AppHandle,
    dir: PathBuf,
    covers_on: bool,
    avatars_on: bool,
    albums_on: bool,
    generation: u64,
) {
    let artists: Vec<String> = if avatars_on {
        let state = app.state::<LibraryState>();
        
        match state.0.lock() {
            Ok(lib) => lib.get_artists().into_iter().map(|p| p.name).collect(),
            Err(_) => Vec::new(),
        }
    } else {
        Vec::new()
    };

    let albums: Vec<String> = if albums_on {
        let state = app.state::<LibraryState>();
        
        match state.0.lock() {
            Ok(lib) => lib.pending_external_album_names(),
            Err(_) => Vec::new(),
        }
    } else {
        Vec::new()
    };

    let (cover_groups, override_paths, cover_present_paths): (
        Vec<CoverGroup>,
        HashSet<String>,
        HashSet<String>,
    ) = if covers_on {
        let state = app.state::<LibraryState>();
        
        match state.0.lock() {
            Ok(lib) => {
                let overrides = lib.override_cover_paths();
                let present = lib.cover_present_paths();
                let mut by_key: std::collections::HashMap<String, CoverGroup> =
                    std::collections::HashMap::new();
                for t in lib.get_all_tracks_light() {
                    let artist = t.artist.unwrap_or_default();
                    let album = t.album.unwrap_or_default();
                    let title = t.title.unwrap_or_default();
                    let key = external::track_cover_key(&artist, &album, &title);
                    if key.is_empty() {
                        continue;
                    }
                    by_key
                        .entry(key)
                        .or_insert_with(|| CoverGroup {
                            artist,
                            album,
                            title,
                            paths: Vec::new(),
                        })
                        .paths
                        .push(t.file_path);
                }
                (by_key.into_values().collect(), overrides, present)
            }
            Err(_) => (Vec::new(), HashSet::new(), HashSet::new()),
        }
    } else {
        (Vec::new(), HashSet::new(), HashSet::new())
    };

    let artist_settled = if avatars_on {
        external::artist_settled_keys(&dir)
    } else {
        HashSet::new()
    };
    let pending_artists: Vec<String> = artists
        .into_iter()
        .filter(|a| {
            !a.trim().is_empty() && !artist_settled.contains(&external::artist_image_key(a))
        })
        .collect();

    let (cover_settled, cover_local) = if covers_on {
        (external::cover_settled_keys(&dir), external::cover_local_keys(&dir))
    } else {
        (HashSet::new(), HashSet::new())
    };
    let pending_covers: Vec<CoverGroup> = cover_groups
        .into_iter()
        .filter(|g| {
            let key = external::track_cover_key(&g.artist, &g.album, &g.title);
            if cover_settled.contains(&key) {
                return false;
            }
            let all_local = g
                .paths
                .iter()
                .all(|p| override_paths.contains(p) || cover_present_paths.contains(p));
            !(cover_local.contains(&key) && all_local)
        })
        .collect();

    let total = pending_artists.len() + pending_covers.len() + albums.len();
    if total == 0 {
        report_external_progress(&app, 0, 0);
        return;
    }

    report_external_progress(&app, 0, total);

    let mut tasks: Vec<PrepTask> = Vec::with_capacity(total);
    {
        let mut ai = pending_artists.into_iter();
        let mut ci = pending_covers.into_iter();
        let mut bi = albums.into_iter();
        loop {
            let mut pushed = false;
            if let Some(a) = ai.next() {
                tasks.push(PrepTask::Artist(a));
                pushed = true;
            }
            if let Some(c) = ci.next() {
                tasks.push(PrepTask::Cover(c));
                pushed = true;
            }
            if let Some(b) = bi.next() {
                tasks.push(PrepTask::Album(b));
                pushed = true;
            }
            if !pushed {
                break;
            }
        }
    }

    let tasks = Arc::new(tasks);
    let cursor = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicUsize::new(0));
    let none_keys = Arc::new(Mutex::new(Vec::<String>::new()));
    let override_paths = Arc::new(override_paths);
    let cover_present_paths = Arc::new(cover_present_paths);
    let dir = Arc::new(dir);

    let worker_count = EXTERNAL_PREP_CONCURRENCY.min(tasks.len()).max(1);
    let mut handles = Vec::with_capacity(worker_count.saturating_sub(1));
    for i in 1..worker_count {
        let app = app.clone();
        let tasks = Arc::clone(&tasks);
        let cursor = Arc::clone(&cursor);
        let done = Arc::clone(&done);
        let none_keys = Arc::clone(&none_keys);
        let override_paths = Arc::clone(&override_paths);
        let cover_present_paths = Arc::clone(&cover_present_paths);
        let dir = Arc::clone(&dir);
        if let Ok(h) = std::thread::Builder::new()
            .name(format!("external-prep-{}", i))
            .spawn(move || {
                external_prep_worker(
                    app,
                    tasks,
                    cursor,
                    done,
                    none_keys,
                    override_paths,
                    cover_present_paths,
                    dir,
                    total,
                    generation,
                )
            })
        {
            handles.push(h);
        }
    }
    external_prep_worker(
        app.clone(),
        Arc::clone(&tasks),
        Arc::clone(&cursor),
        Arc::clone(&done),
        Arc::clone(&none_keys),
        Arc::clone(&override_paths),
        Arc::clone(&cover_present_paths),
        Arc::clone(&dir),
        total,
        generation,
    );
    for h in handles {
        let _ = h.join();
    }

    if external_prep_current(generation) {
        let keys = none_keys.lock().unwrap_or_else(|e| e.into_inner());
        external::mark_track_covers_local(&dir, &keys);
    }
}

#[tauri::command(async)]
fn statistics_add_track_delta(
    state: State<LibraryState>,
    delta: statistics::TrackStatisticsDelta,
) -> Result<(), String> {
    let library = state.lock()?;
    library.add_track_statistics_delta(delta)
}

#[tauri::command(async)]
fn statistics_get_track(
    state: State<LibraryState>,
    file_path: String,
) -> Result<statistics::TrackStatistics, String> {
    let library = state.lock()?;
    library.get_track_statistics(&file_path)
}

#[tauri::command(async)]
fn statistics_sum_listen_count(
    state: State<LibraryState>,
    file_paths: Vec<String>,
) -> Result<i64, String> {
    let library = state.lock()?;
    library.sum_track_listen_count(&file_paths)
}

#[tauri::command(async)]
fn statistics_add_collection_full_listen(
    state: State<LibraryState>,
    kind: statistics::CollectionKind,
    key: String,
) -> Result<(), String> {
    let library = state.lock()?;
    library.add_collection_full_listen(kind, &key)
}

#[tauri::command(async)]
fn statistics_log_listen(
    state: State<LibraryState>,
    event: statistics::ListenEvent,
) -> Result<(), String> {
    let library = state.lock()?;
    library.log_listen(event);
    Ok(())
}

#[tauri::command(async)]
fn statistics_get_year_recap(
    state: State<LibraryState>,
    settings_state: State<SettingsState>,
    year: i32,
) -> Result<recap::YearRecap, String> {
    let separators = settings::get_artist_separators(&settings_state);
    let library = state.lock()?;
    library.year_recap(year, &separators)
}

/// Writes buffered history now: the app may be killed in the background (Android).
#[tauri::command(async)]
fn statistics_flush_history(state: State<LibraryState>) -> Result<(), String> {
    let library = state.lock()?;
    library.flush_history(false)
}

#[tauri::command(async)]
fn statistics_get_recently_played(
    state: State<LibraryState>,
    limit: usize,
) -> Result<Vec<audio_player::TrackMetadata>, String> {
    let library = state.lock()?;
    Ok(library.get_recently_played(limit))
}

#[tauri::command(async)]
fn statistics_get_most_played(
    state: State<LibraryState>,
    limit: usize,
) -> Result<Vec<audio_player::TrackMetadata>, String> {
    let library = state.lock()?;
    Ok(library.get_most_played(limit))
}

#[tauri::command(async)]
fn statistics_get_top_artists(
    state: State<LibraryState>,
    settings_state: State<SettingsState>,
    limit: usize,
) -> Result<Vec<library::TopArtist>, String> {
    let separators = settings::get_artist_separators(&settings_state);
    let library = state.lock()?;
    Ok(library.get_top_artists(limit, &separators))
}

#[tauri::command(async)]
fn statistics_get_top_albums(
    state: State<LibraryState>,
    limit: usize,
) -> Result<Vec<library::TopAlbum>, String> {
    let library = state.lock()?;
    Ok(library.get_top_albums(limit))
}

#[tauri::command(async)]
fn statistics_get_summary_stats(
    state: State<LibraryState>,
) -> Result<library::SummaryStats, String> {
    let library = state.lock()?;
    Ok(library.get_summary_stats())
}

#[tauri::command(async)]
fn statistics_get_recommendations(
    state: State<LibraryState>,
    mood: String,
    familiarity: Option<String>,
    lossless_only: Option<bool>,
    limit: usize,
) -> Result<Vec<audio_player::TrackMetadata>, String> {
    let library = state.lock()?;
    Ok(library.get_recommendations_by_mood(
        &mood,
        familiarity.as_deref().unwrap_or("balanced"),
        lossless_only.unwrap_or(false),
        limit,
    ))
}

#[tauri::command(async)]
fn statistics_get_similar_tracks(
    state: State<LibraryState>,
    file_path: String,
    lossless_only: Option<bool>,
    limit: usize,
) -> Result<Vec<audio_player::TrackMetadata>, String> {
    let library = state.lock()?;
    Ok(library.get_similar_tracks(&file_path, lossless_only.unwrap_or(false), limit))
}

#[tauri::command(async)]
fn statistics_get_taste_profile(
    state: State<LibraryState>,
) -> Result<library::TasteProfile, String> {
    let library = state.lock()?;
    Ok(library.taste_profile())
}

/// Bumped by every deferred settings save; only the latest one writes.
static SETTINGS_SAVE_GENERATION: AtomicU64 = AtomicU64::new(0);
const SETTINGS_SAVE_DELAY: Duration = Duration::from_millis(400);

fn save_settings_now(app: &tauri::AppHandle) {
    if let Some(state) = app.try_state::<SettingsState>()
        && let Ok(s) = state.lock()
            && let Err(e) = settings::save(&s.1, &s.0) {
                eprintln!("Settings save error: {}", e);
            }
}

/// Writes settings.json once a burst of changes is over (EQ sliders call on every input).
fn schedule_settings_save(app: &tauri::AppHandle) {
    let generation = SETTINGS_SAVE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("settings-save".into())
        .spawn(move || {
            std::thread::sleep(SETTINGS_SAVE_DELAY);
            if SETTINGS_SAVE_GENERATION.load(Ordering::SeqCst) == generation {
                save_settings_now(&app);
            }
        });
}

fn eq_persist(
    app: &tauri::AppHandle,
    settings_state: &State<SettingsState>,
    eq: &EqSettings,
) -> Result<(), String> {
    settings_state.lock()?.0.eq_settings = eq.clone();
    schedule_settings_save(app);
    Ok(())
}

#[tauri::command]
fn eq_set_bands(
    app: tauri::AppHandle,
    player_state: State<PlayerState>,
    settings_state: State<SettingsState>,
    bands: Vec<f32>,
) -> Result<(), String> {
    let player = player_state
        .read()?;
    player.set_eq_bands(bands);
    let eq = player.get_eq_settings();
    eq_persist(&app, &settings_state, &eq)
}

#[tauri::command]
fn eq_set_gain(
    app: tauri::AppHandle,
    player_state: State<PlayerState>,
    settings_state: State<SettingsState>,
    gain: f32,
) -> Result<(), String> {
    let player = player_state
        .read()?;
    player.set_eq_gain(gain);
    let eq = player.get_eq_settings();
    eq_persist(&app, &settings_state, &eq)
}

#[tauri::command]
fn eq_set_enabled(
    app: tauri::AppHandle,
    player_state: State<PlayerState>,
    settings_state: State<SettingsState>,
    enabled: bool,
) -> Result<(), String> {
    let player = player_state
        .read()?;
    player.set_eq_enabled(enabled);
    let eq = player.get_eq_settings();
    eq_persist(&app, &settings_state, &eq)
}

#[tauri::command]
fn eq_get_settings(state: State<PlayerState>) -> Result<EqSettings, String> {
    let player = state.read()?;
    Ok(player.get_eq_settings())
}

#[tauri::command]
fn fx_get_settings(state: State<PlayerState>) -> Result<fx::FxSettings, String> {
    Ok(state.read()?.fx_settings())
}

#[tauri::command]
fn fx_set_settings(
    app: tauri::AppHandle,
    player_state: State<PlayerState>,
    settings_state: State<SettingsState>,
    settings: fx::FxSettings,
) -> Result<fx::FxSettings, String> {
    let mut player = player_state.write()?;
    player.set_fx_settings(settings);
    let applied = player.fx_settings();
    drop(player);
    settings_state.lock()?.0.fx_settings = applied.clone();
    schedule_settings_save(&app);
    Ok(applied)
}

fn enhance_update(
    player_state: &State<PlayerState>,
    settings_state: &State<SettingsState>,
    update: impl FnOnce(&mut enhance::EnhanceSettings),
) -> Result<enhance::EnhanceStatus, String> {
    let player = player_state.read()?;
    let mut s = player.enhance_settings();
    update(&mut s);
    player.set_enhance_settings(&s);
    let mut state = settings_state.lock()?;
    state.0.enhance_settings = s;
    settings::save(&state.1, &state.0)?;
    Ok(player.enhance_status())
}

#[tauri::command]
fn enhance_get_status(state: State<PlayerState>) -> Result<enhance::EnhanceStatus, String> {
    Ok(state.read()?.enhance_status())
}

#[tauri::command]
fn enhance_set_enabled(
    player_state: State<PlayerState>,
    settings_state: State<SettingsState>,
    enabled: bool,
) -> Result<enhance::EnhanceStatus, String> {
    enhance_update(&player_state, &settings_state, |s| s.enabled = enabled)
}

/// `device = None` returns to automatic detection.
#[tauri::command]
fn enhance_set_device(
    player_state: State<PlayerState>,
    settings_state: State<SettingsState>,
    device: Option<enhance::DeviceProfile>,
) -> Result<enhance::EnhanceStatus, String> {
    enhance_update(&player_state, &settings_state, |s| s.device = device)
}

/// Options are freeform (bool/string/etc.), stored as JSON values.
#[tauri::command]
fn get_settings(
    state: State<SettingsState>,
) -> Result<std::collections::HashMap<String, serde_json::Value>, String> {
    let state = state.lock()?;
    Ok(state.0.options.clone())
}

#[tauri::command]
fn save_settings(
    state: State<SettingsState>,
    settings: std::collections::HashMap<String, serde_json::Value>,
) -> Result<(), String> {
    let mut state = state.lock()?;
    state.0.options = settings;
    settings::save(&state.1, &state.0)
}

#[cfg(debug_assertions)]
#[derive(serde::Serialize)]
struct DevInfo {
    version: String,
    os: &'static str,
    arch: &'static str,
    debug_build: bool,
    data_dir: String,
}

#[cfg(debug_assertions)]
#[tauri::command]
fn dev_info(app: tauri::AppHandle, state: State<SettingsState>) -> Result<DevInfo, String> {
    Ok(DevInfo {
        version: app.package_info().version.to_string(),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        debug_build: cfg!(debug_assertions),
        data_dir: state.data_dir()?.to_string_lossy().into_owned(),
    })
}

#[cfg(debug_assertions)]
#[tauri::command]
fn dev_open_data_dir(app: tauri::AppHandle, state: State<SettingsState>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dir = state.data_dir()?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[cfg(debug_assertions)]
#[tauri::command]
fn dev_open_devtools(window: tauri::WebviewWindow) {
    window.open_devtools();
}

#[tauri::command]
fn restart_app(app: tauri::AppHandle) {
    app.restart();
}

#[tauri::command]
fn save_player_state(
    state: State<SettingsState>,
    player_state: SavedPlayerState,
) -> Result<(), String> {
    let settings = state.lock()?;
    player_state::save(&settings.1, &player_state)
}

#[tauri::command]
fn load_player_state(state: State<SettingsState>) -> Result<SavedPlayerState, String> {
    let settings = state.lock()?;
    Ok(player_state::load(&settings.1))
}

#[tauri::command]
fn pins_load(state: State<SettingsState>) -> Result<pins::PinsState, String> {
    let settings = state.lock()?;
    Ok(pins::load(&settings.1))
}

#[tauri::command]
fn pins_save(state: State<SettingsState>, pins_state: pins::PinsState) -> Result<(), String> {
    let settings = state.lock()?;
    pins::save(&settings.1, &pins_state)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoverInput {
    source_path: Option<String>,
    /// true = reset cover + accent to the original from file tags.
    reset: Option<bool>,
}

fn read_cover_as_data_url(source_path: &str) -> Result<(String, Option<String>), String> {
    let bytes =
        std::fs::read(source_path).map_err(|e| format!("Не удалось прочитать обложку: {}", e))?;
    let mime = match std::path::Path::new(source_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => "image/jpeg",
    };
    let data_url = format!("data:{};base64,{}", mime, STANDARD.encode(&bytes));
    let accent = audio_player::extract_accent_color(&bytes);
    Ok((data_url, accent))
}

/// title/artist: empty string means "revert to original".
#[tauri::command(async)]
fn track_set_override(
    library: State<LibraryState>,
    settings_state: State<SettingsState>,
    file_path: String,
    title: Option<String>,
    artist: Option<String>,
    cover: Option<CoverInput>,
) -> Result<TrackMetadata, String> {
    let separators = settings::get_artist_separators(&settings_state);
    let mut lib = library.lock()?;
    let artist_before = lib.get_track(&file_path).and_then(|t| t.artist);

    let (cover_data, accent_color, keep_existing_cover) = match cover {
        Some(c) if c.reset.unwrap_or(false) => (None, None, false),
        Some(c) if c.source_path.as_deref().is_some() => {
            let (url, accent) = read_cover_as_data_url(c.source_path.as_deref().unwrap())?;
            (Some(url), accent, false)
        }
        _ => (None, None, true),
    };

    lib.set_track_override(
        &file_path,
        title.as_deref(),
        artist.as_deref(),
        cover_data.as_deref(),
        accent_color.as_deref(),
        keep_existing_cover,
    )?;
    if lib.get_track(&file_path).and_then(|t| t.artist) != artist_before {
        lib.rebuild_artist_playlists(&separators)?;
    }
    drop(lib);

    fetch_track_with_override(&library, &file_path)
}

#[tauri::command(async)]
fn read_image_as_data_url(source_path: String) -> Result<String, String> {
    let (data_url, _) = read_cover_as_data_url(&source_path)?;
    Ok(data_url)
}

/// Clears all track overrides at once ("Reset edits" button in settings).
#[tauri::command(async)]
fn track_clear_all_overrides(library: State<LibraryState>) -> Result<usize, String> {
    let lib = library.lock()?;
    lib.clear_all_track_overrides()
}

fn fetch_track_with_override(
    library: &State<LibraryState>,
    file_path: &str,
) -> Result<TrackMetadata, String> {
    let from_lib = {
        let lib = library.lock()?;
        lib.get_track(file_path).map(|mut t| {
            if t.cover_art.is_none() && lib.has_cover(file_path) {
                t.cover_art = Some(thumbnails::cover_protocol_url(
                    file_path,
                    &thumbnails::embedded_sig(file_path),
                ));
            }
            t
        })
    };
    if let Some(t) = from_lib {
        return Ok(t);
    }

    let mut metadata = AudioPlayer::get_metadata(file_path)?;
    let lib = library.lock()?;
    if let Some(sig) = lib.get_override_cover_sig(file_path) {
        metadata.cover_art = Some(thumbnails::cover_protocol_url(file_path, &sig));
    }
    if let Some(accent) = lib.get_accent_color(file_path) {
        metadata.accent_color = Some(accent);
    }
    Ok(metadata)
}

fn ensure_cover_editable(library: &LibraryState, kind: &str, key: &str) -> Result<(), String> {
    if kind == "playlist" {
        let id = key.parse::<i64>().map_err(|e| e.to_string())?;
        library.lock()?.ensure_not_year_playlist(id)?;
    }
    Ok(())
}

#[tauri::command(async)]
fn cover_set_custom(
    state: State<SettingsState>,
    library: State<LibraryState>,
    kind: String,
    key: String,
    source_path: String,
) -> Result<String, String> {
    ensure_cover_editable(&library, &kind, &key)?;
    let settings = state.lock()?;
    covers::set_custom_cover(&settings.1, &kind, &key, &source_path)
}

#[tauri::command(async)]
fn cover_remove_custom(
    state: State<SettingsState>,
    library: State<LibraryState>,
    kind: String,
    key: String,
) -> Result<(), String> {
    ensure_cover_editable(&library, &kind, &key)?;
    let settings = state.lock()?;
    covers::remove_custom_cover(&settings.1, &kind, &key)
}

#[tauri::command(async)]
fn cover_load_all(state: State<SettingsState>) -> Result<Vec<covers::CustomCoverEntry>, String> {
    let settings = state.lock()?;
    Ok(covers::load_all(&settings.1))
}

#[cfg(target_os = "windows")]
fn set_windows_priority_class() {
    unsafe {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn SetPriorityClass(h_process: *mut std::ffi::c_void, dw_priority_class: u32) -> i32;
        }
        // ABOVE_NORMAL_PRIORITY_CLASS = 0x00008000
        let _ = SetPriorityClass(GetCurrentProcess(), 0x00008000);
    }
}

#[cfg(windows)]
#[tauri::command]
fn windows_media_update(app: tauri::AppHandle, track: Option<smtc::Track>, playing: bool) {
    if let Some(sender) = app.try_state::<smtc::Sender>() {
        let _ = sender.send((track, playing));
    }
}

#[tauri::command]
fn taskbar_set_playing(app: tauri::AppHandle, playing: bool) {
    taskbar::set_playing(&app, playing);
}

#[tauri::command]
fn taskbar_set_modes(app: tauri::AppHandle, shuffled: bool, repeat_track: bool) {
    taskbar::set_modes(&app, shuffled, repeat_track);
}

#[tauri::command(async)]
fn taskbar_set_covers(
    app: tauri::AppHandle,
    prev: Option<String>,
    current: Option<String>,
    next: Option<String>,
    transition: String,
) {
    taskbar::set_covers(&app, prev, current, next, transition);
}

#[tauri::command]
fn mpris_update_metadata(
    app: tauri::AppHandle,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    file_path: Option<String>,
    duration_secs: f64,
) {
    mpris::update_metadata(&app, title, artist, album, file_path, duration_secs);
}

#[tauri::command]
fn mpris_update_playback(state: String, position_secs: f64) {
    mpris::update_playback(&state, position_secs);
}

#[tauri::command(async)]
fn discord_update_presence(payload: discord_rpc::PresencePayload) -> bool {
    discord_rpc::update_presence(payload)
}

#[tauri::command(async)]
fn discord_clear_presence() {
    discord_rpc::clear_presence();
}

fn check_discovery_enabled(app: &tauri::AppHandle) -> Result<(), String> {
    let settings = app.state::<SettingsState>();
    let state = settings.lock()?;
    if cfg!(target_os = "android")
        || !settings::option_bool(&state.0, "show_downloads_page", false)
        || !settings::option_bool(&state.0, "download_discovery", true)
    {
        return Err("Download discovery is disabled".into());
    }
    Ok(())
}

// A single and its album release should not both be recommended as new music.
fn filter_discovery_tracks(app: &tauri::AppHandle, tracks: &mut Vec<external::ExternalSearchTrack>) {
    let separators = settings::get_artist_separators(&app.state::<SettingsState>());
    let state = app.state::<LibraryState>();
    let Ok(library) = state.lock() else {
        tracks.clear();
        return;
    };
    let index = library.catalog_artist_title_index(&separators);
    drop(library);
    let prepared = external::prepare_artist_separators(&separators);
    tracks.retain(|t| !t.in_library && !index.contains_recording(&t.artist, &t.title, &prepared));
}

#[tauri::command]
async fn downloads_discover_artist(
    app: tauri::AppHandle,
    name: String,
) -> Result<external::discovery::ArtistDiscovery, String> {
    run_blocking(move || {
        check_discovery_enabled(&app)?;
        let mut result = external::discovery::for_artist(&name)?;
        filter_discovery_tracks(&app, &mut result.tracks);
        if !result.releases.is_empty() {
            let separators = settings::get_artist_separators(&app.state::<SettingsState>());
            let (index, today) = {
                let state = app.state::<LibraryState>();
                let library = state.lock()?;
                (library.catalog_artist_title_index(&separators), library.local_date().map_err(|e| e.to_string())?)
            };
            external::discovery::filter_releases(
                &mut result, &index, &external::prepare_artist_separators(&separators), &today,
            );
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
async fn downloads_discover_tracks(
    app: tauri::AppHandle,
    artist_id: u64,
) -> Result<Vec<external::ExternalSearchTrack>, String> {
    run_blocking(move || {
        check_discovery_enabled(&app)?;
        let mut tracks = external::discovery::top_tracks(artist_id)?;
        filter_discovery_tracks(&app, &mut tracks);
        Ok(tracks)
    })
    .await
}

/// Paginated catalog search (Deezer, iTunes fill-in); marks `in_library`.
#[tauri::command]
async fn downloads_search(
    app: tauri::AppHandle,
    query: String,
    artist: Option<String>,
    title: Option<String>,
    index: Option<u32>,
    limit: Option<u32>,
) -> Result<external::ExternalSearchPage, String> {
    run_blocking(move || {
        let mut page = external::search_tracks(
            &query,
            artist.as_deref(),
            title.as_deref(),
            index.unwrap_or(0),
            limit.unwrap_or(30),
        )?;
        mark_in_library(
            &app,
            page.tracks
                .iter_mut()
                .map(|t| (t.artist.as_str(), t.title.as_str(), t.album.as_deref(), &mut t.in_library)),
        );
        Ok(page)
    })
    .await
}

#[tauri::command]
async fn downloads_resolve_link(
    app: tauri::AppHandle,
    url: String,
) -> Result<downloader::LinkResult, String> {
    run_blocking(move || {
        let mut result = downloader::resolve_link(&app, &url)?;
        mark_in_library(
            &app,
            result
                .tracks
                .iter_mut()
                .map(|t| (t.artist.as_str(), t.title.as_str(), t.album.as_deref(), &mut t.in_library)),
        );
        Ok(result)
    })
    .await
}

/// `in_library`: same title, an overlapping artist and compatible albums.
fn mark_in_library<'a>(
    app: &tauri::AppHandle,
    tracks: impl Iterator<Item = (&'a str, &'a str, Option<&'a str>, &'a mut bool)>,
) {
    let separators = settings::get_artist_separators(&app.state::<SettingsState>());
    let lib_index = app
        .state::<LibraryState>()
        .0
        .lock()
        .map(|lib| lib.catalog_artist_title_index(&separators))
        .unwrap_or_default();
    if lib_index.by_title.is_empty() {
        return;
    }
    let prepared_seps = external::prepare_artist_separators(&separators);
    for (artist, title, album, in_library) in tracks {
        let Some(local_versions) = lib_index.by_title.get(&external::title_match_key(title)) else {
            continue;
        };
        let artists = external::split_artists_for_match_prepared(artist, &prepared_seps);
        let album_key = album.map(external::album_match_key).unwrap_or_default();
        *in_library = local_versions.iter().any(|v| {
            artists.iter().any(|a| v.artists.contains(a))
                && (album_key.is_empty() || v.album_key.is_empty() || v.album_key == album_key)
        });
    }
}

#[tauri::command]
async fn downloads_album(
    app: tauri::AppHandle,
    album_id: u64,
) -> Result<Option<external::ExternalAlbumDetail>, String> {
    run_blocking(move || {
        let mut detail = external::discovery::album(album_id)?;
        if let Some(d) = detail.as_mut() {
            mark_in_library(
                &app,
                d.tracks
                    .iter_mut()
                    .map(|t| (t.artist.as_str(), t.title.as_str(), t.album.as_deref(), &mut t.in_library)),
            );
        }
        Ok(detail)
    })
    .await
}

#[tauri::command]
async fn downloads_artist(
    app: tauri::AppHandle,
    artist_id: u64,
) -> Result<Option<external::ExternalArtistDetail>, String> {
    run_blocking(move || {
        let mut detail = external::artist_detail(artist_id)?;
        if let Some(d) = detail.as_mut() {
            mark_in_library(
                &app,
                d.top_tracks
                    .iter_mut()
                    .map(|t| (t.artist.as_str(), t.title.as_str(), t.album.as_deref(), &mut t.in_library)),
            );
        }
        Ok(detail)
    })
    .await
}

/// The catalog used for both the artist track count and the full track list.
#[tauri::command]
async fn downloads_artist_tracks(
    app: tauri::AppHandle,
    artist_id: u64,
    releases: Vec<external::DeezerRelease>,
) -> Result<Vec<external::ArtistRecording>, String> {
    run_blocking(move || {
        let mut tracks = external::artist_tracks(artist_id, &releases)?;
        mark_in_library(
            &app,
            tracks.iter_mut().map(|item| &mut item.track)
                .map(|t| (t.artist.as_str(), t.title.as_str(), t.album.as_deref(), &mut t.in_library)),
        );
        Ok(tracks)
    })
    .await
}

#[tauri::command]
fn downloads_enqueue(app: tauri::AppHandle, requests: Vec<downloader::DownloadRequest>) -> Vec<u64> {
    downloader::enqueue(&app, requests)
}

#[tauri::command]
fn downloads_snapshot(app: tauri::AppHandle) -> downloader::QueueSnapshot {
    downloader::snapshot(&app)
}

/// Cancels an active job or removes a finished one.
#[tauri::command(async)]
fn downloads_cancel(app: tauri::AppHandle, id: u64) {
    downloader::cancel(&app, id);
}

#[tauri::command(async)]
fn downloads_cancel_all(app: tauri::AppHandle) {
    downloader::cancel_all(&app);
}

/// `ids` omitted = retry every failed job.
#[tauri::command]
fn downloads_retry(app: tauri::AppHandle, ids: Option<Vec<u64>>) {
    downloader::retry(&app, ids);
}

#[tauri::command]
fn downloads_clear_finished(app: tauri::AppHandle) {
    downloader::clear_finished(&app);
}

/// Frontend uses this path to tell whether a track was downloaded by the app.
#[tauri::command]
fn downloads_dir_path(app: tauri::AppHandle) -> String {
    downloader::downloads_dir(&app).to_string_lossy().into_owned()
}

/// `folder_path` = None/empty resets to the default "LFMusic Downloads" folder.
#[tauri::command]
async fn downloads_set_dir(
    app: tauri::AppHandle,
    folder_path: Option<String>,
) -> Result<String, String> {
    run_blocking(move || {
        let (old_dir, new_dir) = downloader::set_downloads_dir(&app, folder_path);

        if !downloader::same_path(&old_dir, &new_dir) {
            let separators = settings::get_artist_separators(&app.state::<SettingsState>());
            let old = old_dir.to_string_lossy().to_string();
            let new = new_dir.to_string_lossy().to_string();

            let state = app.state::<LibraryState>();
            let needs_add = {
                let mut library = state.lock()?;
                if library.covering_folder(&old).as_deref() == Some(old.as_str()) {
                    library.remove_folder(
                        old,
                        &separators,
                        Some(audio_feature_progress_emitter(app.clone())),
                    )?;
                }
                library.covering_folder(&new).is_none()
            };
            if needs_add {
                MusicLibrary::add_folder_unlocked(
                    &state.0,
                    new,
                    &separators,
                    Some(audio_feature_progress_emitter(app.clone())),
                    scan_progress_emitter(app.clone()),
                )?;
                external::credits::start(&app, false)?;
            }
            let _ = app.emit("downloads_library_updated", ());
        }

        Ok(new_dir.to_string_lossy().to_string())
    })
    .await
}

#[tauri::command]
fn open_folder_in_explorer(path: String) -> Result<(), String> {
    if !std::path::Path::new(&path).is_dir() {
        return Err("Папка недоступна".to_string());
    }
    #[cfg(windows)]
    {
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let hinst = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecute returns HINSTANCE > 32 on success.
        if hinst.0 as isize <= 32 {
            return Err("Не удалось открыть папку".to_string());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        let mut cmd = std::process::Command::new("open");
        #[cfg(all(unix, not(target_os = "macos")))]
        let mut cmd = std::process::Command::new("xdg-open");
        cmd.arg(&path);
        cmd.spawn()
            .map_err(|e| format!("Не удалось открыть папку: {}", e))?;
        return Ok(());
    }
}

#[tauri::command(async)]
fn downloads_delete_track(app: tauri::AppHandle, file_path: String) -> Result<(), String> {
    downloader::delete_downloaded_track(&app, &file_path)
}

#[tauri::command]
fn downloads_get_settings(app: tauri::AppHandle) -> settings::DownloaderSettings {
    downloader::get_settings(&app)
}

#[tauri::command]
fn downloads_set_settings(
    app: tauri::AppHandle,
    settings: settings::DownloaderSettings,
) -> Result<(), String> {
    downloader::set_settings(&app, settings)
}

/// Local status, no network.
#[tauri::command]
async fn tools_status(app: tauri::AppHandle) -> Result<downloader::ToolsState, String> {
    run_blocking(move || Ok(downloader::tools_state(&app))).await
}

#[tauri::command]
async fn tools_check_updates(app: tauri::AppHandle) -> Result<downloader::ToolsState, String> {
    run_blocking(move || downloader::check_updates(&app)).await
}

/// `tools` omitted = install everything missing and update what's outdated.
#[tauri::command]
async fn tools_install(
    app: tauri::AppHandle,
    tools: Option<Vec<downloader::tools::Tool>>,
) -> Result<downloader::ToolsState, String> {
    run_blocking(move || downloader::install(&app, tools)).await
}

/// Removes the app-managed copies (system ones on PATH are left alone).
#[tauri::command]
async fn tools_remove(app: tauri::AppHandle) -> Result<downloader::ToolsState, String> {
    run_blocking(move || downloader::remove_tools(&app)).await
}

fn spawn_track_end_watcher(app: tauri::AppHandle, signal: Arc<SinkEndSignal>) {
    std::thread::Builder::new()
        .name("track-end-watcher".into())
        .spawn(move || loop {
            signal.wait_for_finish();
            let player_state = app.state::<PlayerState>();
            let finished_path = match player_state.0.write() {
                Ok(mut player) => player.poll_finished(),
                Err(_) => None,
            };
            if let Some(path) = finished_path {
                let _ = app.emit("track_ended", path);
            }
        })
        .expect("Не удалось запустить поток отслеживания окончания трека");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "windows")]
    set_windows_priority_class();

    // WebKitGTK's Skia compositor flashes the end state of transitions (2.54, Wayland);
    // TextureMapper does not. An explicit user value wins.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_USE_SKIA_FOR_COMPOSITION").is_none() {
        // SAFETY: runs at startup, before any other thread is spawned.
        unsafe { std::env::set_var("WEBKIT_USE_SKIA_FOR_COMPOSITION", "0") };
    }

    let player = AudioPlayer::new().expect("Не удалось инициализировать аудиоплеер");
    let track_end_signal = player.sink_end_signal();

    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("lfmusic-cover", |ctx, request, responder| {
            thumbnails::protocol_handler(ctx, request, responder);
        })
        .register_asynchronous_uri_scheme_protocol("lfmusic-external", |ctx, request, responder| {
            external::protocol_handler(ctx, request, responder);
        })
        .register_asynchronous_uri_scheme_protocol("lfmusic-snippet", |ctx, request, responder| {
            snippets::protocol_handler(ctx, request, responder);
        })
        .setup(move |app| {
            #[cfg(target_os = "windows")]
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            #[cfg(any(target_os = "windows", target_os = "android"))]
            app.manage(updater::PendingUpdate::default());

            let app_data_dir = app
                .path()
                .app_data_dir()
                .expect("Не удалось получить директорию данных приложения");

            #[cfg(not(target_os = "android"))]
            downloader::preview::cleanup(&std::env::temp_dir());
            let app_settings = settings::load(&app_data_dir);

            let player_state = app.state::<PlayerState>();
            let player = player_state.0.read().expect("Lock error");
            player.set_eq_settings(app_settings.eq_settings.clone());
            player.set_enhance_settings(&app_settings.enhance_settings);
            drop(player);
            player_state.write().expect("Lock error").set_fx_settings(app_settings.fx_settings.clone());

            let dev_mode = cfg!(debug_assertions) && settings::option_bool(&app_settings, "dev_mode", false);

            // Must be managed before code below calls app.state::<SettingsState>().
            app.manage(SettingsState(Mutex::new((
                app_settings,
                app_data_dir.clone(),
            ))));

            let external_marker_dir = app_data_dir.clone();
            let mut library =
                MusicLibrary::new(app_data_dir.clone()).expect("Не удалось инициализировать библиотеку");

            let separators = {
                let s = app.state::<SettingsState>();
                settings::get_artist_separators(&s)
            };
            if let Err(e) = library.ensure_artist_playlists(&separators) {
                eprintln!("Ошибка инициализации плейлистов исполнителей: {}", e);
            }

            if let Err(e) = library.ensure_year_playlist() {
                eprintln!("Year playlist: {e}");
            }
            if let Err(e) = library.ensure_favorites_playlist() {
                eprintln!("Ошибка инициализации плейлиста избранного: {}", e);
            }

            {
                let marker = external_marker_dir.join("external_album.version");
                let current = std::fs::read_to_string(&marker)
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .unwrap_or(0);
                const EXTERNAL_ALBUM_CACHE_VERSION: u32 = 1;
                if current < EXTERNAL_ALBUM_CACHE_VERSION {
                    let _ = library.clear_external_album_negative_cache();
                    let _ = std::fs::write(&marker, EXTERNAL_ALBUM_CACHE_VERSION.to_string());
                }
            }

            app.manage(LibraryState(Mutex::new(library)));

            spawn_track_end_watcher(app.handle().clone(), track_end_signal.clone());

            // Built after every state is managed: on Android the WebView can call in during setup.
            // The window has `create: false`, so devtools exist only in dev mode.
            let window_config = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == "main")
                .cloned()
                .expect("Нет конфигурации главного окна");
            let builder = tauri::WebviewWindowBuilder::from_config(app.handle(), &window_config)?
                .devtools(dev_mode);
            #[cfg(target_os = "windows")]
            let builder = builder.additional_browser_args(
                "--disable-background-networking \
                 --disable-component-update \
                 --disable-domain-reliability \
                 --disable-sync \
                 --disable-translate \
                 --disable-speech-api \
                 --renderer-process-limit=1 \
                 --disk-cache-size=33554432 \
                 --disable-features=msEdgeMouseGestureSupported,msEdgeMiniMenu,msEdgeVisualSearch,AutofillServerCommunication,Translate,OptimizationHints,MediaRouter"
            );
            builder.build()?;

            window_state::restore_main_window_geometry(app, &app_data_dir);

            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main")
                && let Ok(hwnd) = window.hwnd() {
                    taskbar::init(&app.handle().clone(), hwnd.0 as isize);
                    let events = app.handle().clone();
                    let covers = app.handle().clone();
                    match smtc::start(hwnd.0 as isize, move |action| {
                        let _ = events.emit("taskbar_media", action);
                    }, move |path| {
                        let bytes = thumbnails::cover_bytes(&covers, path, 256)?;
                        let image = image::load_from_memory(&bytes).ok()?;
                        let mut png = std::io::Cursor::new(Vec::new());
                        image.write_to(&mut png, image::ImageFormat::Png).ok()?;
                        Some(png.into_inner())
                    }) {
                        Ok(sender) => { app.manage(sender); }
                        Err(error) => eprintln!("Windows media controls: {error}"),
                    }
                }

            #[cfg(target_os = "linux")]
            {
                let cover_dir = app
                    .path()
                    .app_cache_dir()
                    .unwrap_or_else(|_| app_data_dir.clone());
                let _ = std::fs::create_dir_all(&cover_dir);
                mpris::init(&app.handle().clone(), cover_dir);

                if let Ok(data_dir) = app.path().data_dir() {
                    std::thread::spawn(move || desktop_entry::register(data_dir));
                }
            }

            Ok(())
        })
        .manage(PlayerState(RwLock::new(player)))
        .manage(downloader::DownloaderState::default())
        .manage(downloader::preview::State::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            player_play,
            player_play_crossfade,
            playlist_mix_waveform,
            playlist_mix_preview,
            player_play_paused,
            player_pause,
            player_resume,
            player_stop,
            player_set_volume,
            player_seek,
            player_seek_crossfade,
            player_get_status,
            player_get_spectrum,
            player_set_spectrum_enabled,
            get_track_metadata,
            get_cover_art,
            get_original_cover_art,
            get_track_lyrics,
            library_get_folders,
            library_add_folder,
            library_add_android_music_folders,
            library_remove_folder,
            library_get_catalog_paths,
            library_get_tracks_by_paths,
            library_list_genres,
            library_search,
            library_resume_audio_features,
            library_audio_features_status,
            library_move_track_to_top,
            library_cleanup,
            library_rescan,
            library_rebuild_artists,
            playlist_get_all,
            playlist_get_tracks,
            playlist_create,
            playlist_rename,
            playlist_delete,
            playlist_add_track,
            playlist_remove_track,
            playlist_move_track_to_top,
            playlist_get_ids_for_track,
            playlist_get_track_paths,
            album_get_track_order,
            album_set_track_order,
            external_album_layout,
            external_artist_image,
            external_track_cover,
            external_load_cached_artist_images,
            external_prepare,
            downloads_discover_artist,
            downloads_discover_tracks,
            downloads_search,
            downloads_resolve_link,
            downloads_album,
            downloads_artist,
            downloads_artist_tracks,
            downloader::preview::prepare_preview,
            downloader::preview::release_preview,
            downloader::preview::preview_playing,
            downloads_enqueue,
            downloads_snapshot,
            downloads_cancel,
            downloads_cancel_all,
            downloads_retry,
            downloads_clear_finished,
            downloads_dir_path,
            downloads_set_dir,
            downloads_delete_track,
            downloads_get_settings,
            downloads_set_settings,
            tools_status,
            tools_check_updates,
            tools_install,
            tools_remove,
            statistics_add_track_delta,
            statistics_get_track,
            statistics_sum_listen_count,
            statistics_add_collection_full_listen,
            statistics_log_listen,
            statistics_flush_history,
            statistics_get_year_recap,
            statistics_get_recently_played,
            statistics_get_most_played,
            statistics_get_top_artists,
            statistics_get_top_albums,
            statistics_get_summary_stats,
            statistics_get_recommendations,
            statistics_get_similar_tracks,
            statistics_get_taste_profile,
            eq_set_bands,
            eq_set_gain,
            eq_set_enabled,
            eq_get_settings,
            fx_get_settings,
            fx_set_settings,
            enhance_get_status,
            enhance_set_enabled,
            enhance_set_device,
            get_settings,
            save_settings,
            #[cfg(debug_assertions)]
            dev_info,
            #[cfg(debug_assertions)]
            dev_open_data_dir,
            #[cfg(debug_assertions)]
            dev_open_devtools,
            restart_app,
            updater::update_check,
            updater::update_install,
            save_player_state,
            load_player_state,
            pins_load,
            pins_save,
            cover_set_custom,
            cover_remove_custom,
            cover_load_all,
            track_set_override,
            track_clear_all_overrides,
            get_original_track,
            read_image_as_data_url,
            window_state::toggle_window_fullscreen,
            window_state::toggle_window_maximize,
            open_folder_in_explorer,
            #[cfg(windows)]
            windows_media_update,
            taskbar_set_playing,
            taskbar_set_modes,
            taskbar_set_covers,
            mpris_update_metadata,
            mpris_update_playback,
            discord_update_presence,
            discord_clear_presence,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                // Kill any running yt-dlp/ffmpeg, or they would outlive the app.
                downloader::shutdown(app_handle);
                if SETTINGS_SAVE_GENERATION.load(Ordering::SeqCst) > 0 {
                    save_settings_now(app_handle);
                }
                if let Some(state) = app_handle.try_state::<LibraryState>()
                    && let Ok(library) = state.0.lock()
                        && let Err(e) = library.shutdown() {
                            eprintln!("Library shutdown error: {}", e);
                        }
            }
        });
}

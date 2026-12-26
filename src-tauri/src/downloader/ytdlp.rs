use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::Value;

use super::matching::Candidate;
use super::tools::{self, Resolved};
use super::{ErrorKind, JobError};

/// Where to look for a catalog track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    YouTubeMusic,
    YouTube,
    SoundCloud,
    Bandcamp,
    Bilibili,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::YouTubeMusic => "YouTube Music",
            Source::YouTube => "YouTube",
            Source::SoundCloud => "SoundCloud",
            Source::Bandcamp => "Bandcamp",
            Source::Bilibili => "Bilibili",
        }
    }
}

/// Cancellation handle for one job: the running process (if any) and a flag.
#[derive(Default)]
pub struct Control {
    cancelled: AtomicBool,
    pid: Mutex<Option<u32>>,
}

impl Control {
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(pid) = *self.pid.lock().unwrap_or_else(|e| e.into_inner()) {
            kill_tree(pid);
        }
    }

    pub fn check(&self) -> Result<(), JobError> {
        if self.is_cancelled() {
            Err(JobError::cancelled())
        } else {
            Ok(())
        }
    }

    /// Sleeps in short slices so cancellation stays responsive.
    pub fn sleep(&self, d: Duration) -> Result<(), JobError> {
        let end = std::time::Instant::now() + d;
        while std::time::Instant::now() < end {
            self.check()?;
            std::thread::sleep(Duration::from_millis(100));
        }
        self.check()
    }
}

/// Kills the whole process tree: PyInstaller yt-dlp is a bootloader plus interpreter, and it spawns
/// ffmpeg.
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = tools::command(Path::new("taskkill"))
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        // Processes run in their own group (see `spawn`), so the negative PID targets the whole
        // group.
        let _ = std::process::Command::new("kill")
            .arg("-KILL")
            .arg(format!("-{}", pid))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn base_command(tools: &Resolved) -> std::process::Command {
    let mut cmd = tools::command(&tools.ytdlp);
    cmd.args([
        "--ignore-config",
        "--no-color",
        "--encoding",
        "utf-8",
        "--socket-timeout",
        "20",
        "--retries",
        "5",
        "--fragment-retries",
        "5",
        "--extractor-retries",
        "3",
    ]);
    if let Some(deno) = &tools.deno {
        cmd.arg("--js-runtimes")
            .arg(format!("deno:{}", tools::path_arg(deno)));
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd
}

fn spawn(mut cmd: std::process::Command, control: &Control) -> Result<Child, JobError> {
    control.check()?;
    let child = cmd.spawn().map_err(|e| {
        JobError::new(ErrorKind::ToolMissing, format!("Не удалось запустить yt-dlp: {}", e))
    })?;
    *control.pid.lock().unwrap_or_else(|e| e.into_inner()) = Some(child.id());
    if control.is_cancelled() {
        kill_tree(child.id());
    }
    Ok(child)
}

fn finish(
    mut child: Child,
    control: &Control,
    on_wait: Option<&mut dyn FnMut()>,
) -> Result<std::process::ExitStatus, JobError> {
    let status = match on_wait {
        None => child.wait(),
        Some(on_wait) => loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Err(error) => break Err(error),
                Ok(None) => {
                    on_wait();
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        },
    };
    *control.pid.lock().unwrap_or_else(|e| e.into_inner()) = None;
    control.check()?;
    status.map_err(|e| JobError::new(ErrorKind::Unknown, e.to_string()))
}

fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Runs yt-dlp to completion, returning stdout or a classified error.
fn run_capture(cmd: std::process::Command, control: &Control) -> Result<String, JobError> {
    let mut child = spawn(cmd, control)?;
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let status = finish(child, control, None)?;
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    if !status.success() {
        return Err(classify(&stderr));
    }
    Ok(stdout)
}

fn str_field(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .filter_map(|k| v.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(str::to_string)
}

fn encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0F) as usize] as char);
            }
        }
    }
    out
}

fn http_client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .tls_backend_preconfigured(crate::util::http_tls())
            .user_agent("Mozilla/5.0 (compatible; LFMusic/1.2)")
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(6))
            .build()
            .expect("Failed to build HTTP client")
    })
}

fn normalize_bandcamp_track_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    // Bandcamp's fuzzysearch endpoint sometimes duplicates the origin prefix.
    let start = trimmed
        .rfind("https://")
        .or_else(|| trimmed.rfind("http://"))
        .unwrap_or(0);
    let url = &trimmed[start..];
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return None;
    }
    let rest = url.split_once("://")?.1;
    let (host, path) = rest.split_once('/')?;
    if !host.ends_with(".bandcamp.com") || !path.starts_with("track/") {
        return None;
    }
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    Some(clean.replacen("http://", "https://", 1))
}

fn parse_bandcamp_autocomplete(body: &Value, count: usize) -> Vec<String> {
    let Some(items) = body.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut urls = Vec::new();
    for item in items {
        if item.get("type").and_then(Value::as_str) != Some("t") {
            continue;
        }
        let Some(raw_url) = item.get("url").and_then(Value::as_str) else {
            continue;
        };
        let Some(url) = normalize_bandcamp_track_url(raw_url) else {
            continue;
        };
        if !urls.contains(&url) {
            urls.push(url);
        }
        if urls.len() >= count {
            break;
        }
    }
    urls
}

fn entry_url(v: &Value) -> Option<String> {
    if let Some(url) = str_field(v, &["webpage_url", "original_url", "url"])
        .filter(|u| u.starts_with("http"))
    {
        return Some(url);
    }
    if str_field(v, &["ie_key", "extractor_key"])
        .is_some_and(|k| k.eq_ignore_ascii_case("bilibili"))
        && let Some(id) = str_field(v, &["id"])
    {
        return Some(format!("https://www.bilibili.com/video/{}", id));
    }
    None
}

fn entry_uploader(v: &Value) -> String {
    if let Some(s) = str_field(v, &["channel", "uploader", "artist"]) {
        return s;
    }
    v.get("artists")
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .find(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_default()
}

fn is_preview_entry(v: &Value) -> bool {
    if v.get("is_preview").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    if let Some(formats) = v.get("formats").and_then(Value::as_array)
        && !formats.is_empty()
    {
        let has_non_preview = formats.iter().any(|f| {
            let id = f
                .get("format_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            let note = f
                .get("format_note")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            !id.contains("preview") && !note.contains("preview")
        });
        if !has_non_preview {
            return true;
        }
    }
    false
}

fn entry_to_candidate(v: &Value) -> Option<Candidate> {
    Some(Candidate {
        url: entry_url(v)?,
        title: str_field(v, &["title"])?,
        uploader: entry_uploader(v),
        duration_secs: v.get("duration").and_then(Value::as_f64),
    })
}

fn search_bandcamp(
    tools: &Resolved,
    query: &str,
    count: u32,
    control: &Control,
    on_wait: Option<&mut dyn FnMut()>,
) -> Result<Vec<Candidate>, JobError> {
    control.check()?;
    let api_url = format!(
        "https://bandcamp.com/api/fuzzysearch/1/app_autocomplete?q={}&param_with_locations=false",
        encode_query(query)
    );
    let resp = http_client()
        .get(&api_url)
        .send()
        .map_err(|e| JobError::new(ErrorKind::Network, format!("Bandcamp search failed: {}", e)))?;
    if !resp.status().is_success() {
        return Err(JobError::new(
            ErrorKind::Network,
            format!("Bandcamp HTTP {}", resp.status().as_u16()),
        ));
    }
    let body: Value = resp
        .json()
        .map_err(|e| JobError::new(ErrorKind::Unknown, format!("Bandcamp JSON error: {}", e)))?;
    let urls = parse_bandcamp_autocomplete(&body, count as usize);
    if urls.is_empty() {
        return Ok(Vec::new());
    }
    let mut cmd = base_command(tools);
    cmd.args(["--dump-json", "--ignore-errors", "--no-playlist", "--"]);
    for url in &urls {
        cmd.arg(url);
    }
    let mut child = spawn(cmd, control)?;
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let status = finish(child, control, on_wait)?;
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    let found: Vec<Candidate> = stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter(|v| !is_preview_entry(v))
        .filter_map(|v| entry_to_candidate(&v))
        .collect();
    if found.is_empty() && !status.success() {
        return Err(classify(&stderr));
    }
    Ok(found)
}

/// YouTube/YouTube Music/Bilibili use --flat-playlist; SoundCloud flat entries lack durations,
/// and Bandcamp searches via fuzzysearch JSON before probing track URLs with yt-dlp.
pub fn search(
    tools: &Resolved,
    source: Source,
    query: &str,
    count: u32,
    control: &Control,
    on_wait: Option<&mut dyn FnMut()>,
) -> Result<Vec<Candidate>, JobError> {
    if source == Source::Bandcamp {
        return search_bandcamp(tools, query, count, control, on_wait);
    }
    let mut cmd = base_command(tools);
    cmd.arg("--dump-json").arg("--ignore-errors");
    match source {
        Source::YouTubeMusic => {
            cmd.arg("--flat-playlist")
                .arg("--playlist-end")
                .arg(count.to_string())
                .arg(format!(
                    "https://music.youtube.com/search?q={}#songs",
                    encode_query(query)
                ));
        }
        Source::YouTube => {
            cmd.arg("--flat-playlist")
                .arg(format!("ytsearch{}:{}", count, query));
        }
        Source::SoundCloud => {
            cmd.arg(format!("scsearch{}:{}", count, query));
        }
        Source::Bilibili => {
            cmd.arg("--flat-playlist")
                .arg(format!("bilisearch{}:{}", count, query));
        }
        Source::Bandcamp => unreachable!(),
    }
    // --ignore-errors exits non-zero if any entry failed: keep whatever parsed.
    let mut child = spawn(cmd, control)?;
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let status = finish(child, control, on_wait)?;
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    let found: Vec<Candidate> = stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter_map(|v| entry_to_candidate(&v))
        .collect();
    if found.is_empty() && !status.success() {
        return Err(classify(&stderr));
    }
    Ok(found)
}

pub(super) fn is_bandcamp_full_candidate(target: &super::Target<'_>, cand: &Candidate) -> bool {
    let Some(got) = cand.duration_secs.filter(|s| *s > 0.0) else {
        return false;
    };
    match target.duration_secs.filter(|d| *d > 0) {
        Some(want) => preview_duration_ok(Some(f64::from(want)), got),
        None => true,
    }
}

fn preview_duration_ok(expected: Option<f64>, actual: f64) -> bool {
    if actual <= 0.0 {
        return false;
    }
    match expected.filter(|secs| *secs > 0.0) {
        Some(secs) => {
            let tol = if secs > 45.0 { 10.0 } else { 5.0 };
            (secs - actual).abs() <= tol
        }
        None => true,
    }
}

fn clear_preview_outputs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("original.") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn download_preview(
    tools: &Resolved,
    url: &str,
    dir: &Path,
    control: &Control,
) -> Result<PathBuf, JobError> {
    let mut cmd = base_command(tools);
    cmd.args([
        "--no-playlist",
        "--no-part",
        "--max-filesize",
        "64M",
        "-f",
        PREVIEW_FORMAT_SELECTOR,
        "--print",
        "after_move:filepath",
        "-o",
    ])
    .arg(dir.join("original.%(ext)s"));
    if let Some(ff) = &tools.ffmpeg
        && let Some(parent) = ff.parent().filter(|p| !p.as_os_str().is_empty())
    {
        cmd.arg("--ffmpeg-location").arg(parent);
    }
    cmd.arg("--").arg(url);
    let stdout = run_capture(cmd, control)?;
    let reported = stdout
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(PathBuf::from);
    reported
        .filter(|file| file.parent() == Some(dir) && file.is_file())
        .ok_or_else(|| JobError::new(ErrorKind::NotFound, "Original unavailable"))
}

pub(super) fn verify_audio_duration(file: &Path, expected: Option<f64>, strict: bool) -> bool {
    use lofty::file::AudioFile;
    match lofty::read_from_path(file) {
        Ok(tagged) => preview_duration_ok(expected, tagged.properties().duration().as_secs_f64()),
        Err(_) => {
            if strict {
                return false;
            }
            let ext = file
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase);
            matches!(ext.as_deref(), Some("webm" | "mkv"))
        }
    }
}

/// Finds and downloads a full preview track using the same sources and ranking as normal downloads.
pub(super) fn preview_original(
    tools: &Resolved,
    target: &super::Target<'_>,
    dir: &Path,
    control: &Control,
) -> Result<(PathBuf, String, String), JobError> {
    let query = format!("{} - {}", target.artist, target.title);
    let mut failure: Option<JobError> = None;

    for source in super::SOURCES {
        control.check()?;
        let candidates = match search(tools, source, &query, 8, control, None) {
            Ok(c) => c,
            Err(e) if e.kind == ErrorKind::Cancelled => return Err(e),
            Err(e) => {
                let fatal = matches!(e.kind, ErrorKind::Cookies | ErrorKind::ToolMissing);
                super::keep_most_actionable(&mut failure, e);
                if fatal {
                    break;
                }
                continue;
            }
        };
        let ranked: Vec<Candidate> = super::matching::rank(target, &candidates)
            .into_iter()
            .filter(|c| source != Source::Bandcamp || is_bandcamp_full_candidate(target, c))
            .take(super::CANDIDATES_PER_SOURCE)
            .cloned()
            .collect();
        if ranked.is_empty() {
            super::keep_most_actionable(
                &mut failure,
                JobError::new(ErrorKind::NotFound, "No matching original"),
            );
            continue;
        }
        for cand in ranked {
            control.check()?;
            clear_preview_outputs(dir);
            match download_preview(tools, &cand.url, dir, control) {
                Ok(file) => {
                    let expected = target.duration_secs.map(f64::from).or(cand.duration_secs);
                    let strict = source == Source::Bandcamp;
                    if verify_audio_duration(&file, expected, strict) {
                        return Ok((file, source.label().into(), cand.url));
                    }
                    let _ = std::fs::remove_file(&file);
                    super::keep_most_actionable(
                        &mut failure,
                        JobError::new(ErrorKind::NotFound, "Incomplete preview"),
                    );
                }
                Err(e) if e.kind == ErrorKind::Cancelled => return Err(e),
                Err(e) => {
                    clear_preview_outputs(dir);
                    let next_candidate = e.kind.try_next_candidate();
                    let fatal = matches!(
                        e.kind,
                        ErrorKind::Cookies | ErrorKind::Disk | ErrorKind::ToolMissing
                    );
                    super::keep_most_actionable(&mut failure, e);
                    if fatal {
                        return Err(
                            failure.unwrap_or_else(|| JobError::new(ErrorKind::Unknown, "Error"))
                        );
                    }
                    if !next_candidate {
                        break;
                    }
                }
            }
        }
    }
    Err(failure.unwrap_or_else(|| JobError::new(ErrorKind::NotFound, "No matching original")))
}

/// Metadata for one entry behind a pasted link.
#[derive(Debug, Clone)]
pub struct LinkEntry {
    pub url: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    pub thumbnail: Option<String>,
}

/// Uploader names that carry no artist information.
fn clean_uploader(s: &str) -> String {
    s.trim()
        .trim_end_matches(" - Topic")
        .trim_end_matches("VEVO")
        .trim()
        .to_string()
}

/// "Artist - Title (Official Video)" -> ("Artist", "Title").
pub fn split_artist_title(raw: &str) -> Option<(String, String)> {
    for sep in [" - ", " – ", " — ", " | "] {
        if let Some((a, t)) = raw.split_once(sep) {
            let (a, t) = (a.trim(), strip_video_noise(t));
            if !a.is_empty() && !t.is_empty() {
                return Some((a.to_string(), t));
            }
        }
    }
    None
}

pub fn strip_video_noise(title: &str) -> String {
    const NOISE: &[&str] = &[
        "official", "video", "audio", "lyric", "lyrics", "visualizer", "music video", "mv", "hd",
        "4k", "клип", "премьера", "official music video",
    ];
    let mut out = String::new();
    let mut rest = title;
    while let Some(start) = rest.find(['(', '[']) {
        let close = if rest[start..].starts_with('(') { ')' } else { ']' };
        let Some(len) = rest[start..].find(close) else { break };
        let inner = rest[start + 1..start + len].to_lowercase();
        out.push_str(&rest[..start]);
        if !NOISE.iter().any(|n| inner.contains(n)) {
            out.push_str(&rest[start..=start + len]);
        }
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn best_thumbnail(v: &Value) -> Option<String> {
    if let Some(list) = v.get("thumbnails").and_then(Value::as_array)
        && let Some(url) = list
            .iter()
            .rev()
            .filter_map(|t| t.get("url").and_then(Value::as_str))
            .find(|u| u.starts_with("http"))
        {
            return Some(url.to_string());
        }
    str_field(v, &["thumbnail"])
}

fn entry_to_link(v: &Value) -> Option<LinkEntry> {
    let url = entry_url(v)?;
    let raw_title = str_field(v, &["title"])?;
    let (artist, title) = match (str_field(v, &["artist", "creator"]), str_field(v, &["track"])) {
        (Some(a), Some(t)) => (a, t),
        _ => split_artist_title(&raw_title).unwrap_or_else(|| {
            let uploader = str_field(v, &["channel", "uploader"]).unwrap_or_default();
            (clean_uploader(&uploader), strip_video_noise(&raw_title))
        }),
    };
    Some(LinkEntry {
        url,
        title,
        artist,
        album: str_field(v, &["album"]),
        duration_secs: v
            .get("duration")
            .and_then(Value::as_f64)
            .map(|d| d.round() as u32),
        thumbnail: best_thumbnail(v),
    })
}

/// Probes a link without downloading.
pub fn probe_link(
    tools: &Resolved,
    url: &str,
    control: &Control,
) -> Result<(Option<String>, Vec<LinkEntry>), JobError> {
    let mut cmd = base_command(tools);
    cmd.args(["--dump-single-json", "--flat-playlist", "--playlist-end", "300"])
        .arg(url);
    let stdout = run_capture(cmd, control)?;
    let root: Value = serde_json::from_str(stdout.trim())
        .map_err(|_| JobError::new(ErrorKind::Unknown, "yt-dlp вернул неожиданный ответ"))?;
    let (collection, entries): (Option<String>, Vec<LinkEntry>) =
        match root.get("entries").and_then(Value::as_array) {
            Some(list) => (str_field(&root, &["title"]), list.iter().filter_map(entry_to_link).collect()),
            None => (None, entry_to_link(&root).into_iter().collect()),
        };
    if entries.is_empty() {
        return Err(JobError::new(ErrorKind::NotFound, "По ссылке не найдено аудио"));
    }
    Ok((collection, entries))
}

/// Progress update from a running download.
pub struct Progress {
    pub fraction: Option<f64>,
    pub speed_bps: Option<f64>,
    pub eta_secs: Option<u64>,
}

/// Formats the player can decode as-is (symphonia: no Opus).
const FORMAT_SELECTOR: &str = "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio[ext=mp3]/\
                               bestaudio[acodec=vorbis]/bestaudio/best";
/// Same preference order as `FORMAT_SELECTOR`, excluding 30s preview streams.
const PREVIEW_FORMAT_SELECTOR: &str =
    "bestaudio[ext=m4a][format_id!*=preview]/bestaudio[acodec^=mp4a][format_id!*=preview]/\
     bestaudio[ext=mp3][format_id!*=preview]/bestaudio[acodec=vorbis][format_id!*=preview]/\
     bestaudio[format_id!*=preview]/best[format_id!*=preview]";

const PROGRESS_TAG: &str = "[lfm-progress]";
const FILE_TAG: &str = "[lfm-file]";

fn parse_num(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
}

fn parse_progress(line: &str) -> Option<Progress> {
    let rest = line.trim().strip_prefix(PROGRESS_TAG)?;
    let parts: Vec<&str> = rest.split('|').collect();
    if parts.len() < 5 {
        return None;
    }
    let done = parse_num(parts[0]);
    let total = parse_num(parts[1]).filter(|total| *total > 0.0).or_else(|| parse_num(parts[2]));
    let fraction = match (done, total) {
        (Some(d), Some(t)) if t > 0.0 => Some((d / t).clamp(0.0, 1.0)),
        _ => None,
    };
    Some(Progress {
        fraction,
        speed_bps: parse_num(parts[3]),
        eta_secs: parse_num(parts[4]).map(|v| v as u64),
    })
}

/// Downloads `url`'s audio into `dir` (an empty per-job folder) and returns the produced file.
pub fn download(
    tools: &Resolved,
    url: &str,
    dir: &Path,
    control: &Control,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<PathBuf, JobError> {
    let mut cmd = base_command(tools);
    cmd.args(["--no-playlist", "--no-mtime", "--newline", "--progress", "--no-part"])
        .arg("--progress-template")
        .arg(format!(
            "download:{}%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s",
            PROGRESS_TAG
        ))
        .arg("--print")
        .arg(format!("after_move:{}%(filepath)s", FILE_TAG))
        // Keep progress on stdout even when --print enables quiet mode.
        .arg("--no-quiet")
        .arg("-f")
        .arg(FORMAT_SELECTOR)
        .arg("-o")
        .arg(dir.join("audio.%(ext)s"));
    if let Some(ff) = &tools.ffmpeg
        && let Some(parent) = ff.parent().filter(|p| !p.as_os_str().is_empty()) {
            cmd.arg("--ffmpeg-location").arg(parent);
        }
    cmd.arg("--").arg(url);

    let mut child = spawn(cmd, control)?;
    let err = drain(child.stderr.take());
    let mut reported: Option<PathBuf> = None;
    if let Some(out) = child.stdout.take() {
        let mut reader = BufReader::new(out);
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match reader.read_until(b'\n', &mut raw) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&raw);
            if let Some(p) = parse_progress(&line) {
                on_progress(p);
            } else if let Some(path) = line.trim().strip_prefix(FILE_TAG) {
                let path = path.trim();
                if !path.is_empty() {
                    reported = Some(PathBuf::from(path));
                }
            }
        }
    }
    let status = finish(child, control, None)?;
    let stderr = err.join().unwrap_or_default();
    if !status.success() {
        return Err(classify(&stderr));
    }
    reported
        .filter(|p| p.is_file())
        .or_else(|| {
            std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("audio.") && !n.ends_with(".part") && !n.ends_with(".ytdl"))
                        .unwrap_or(false)
            })
        })
        .ok_or_else(|| JobError::new(ErrorKind::Unknown, "yt-dlp не сохранил файл"))
}

/// Last `ERROR:` line, without yt-dlp's `[extractor] id:` prefix noise.
fn error_line(stderr: &str) -> String {
    let line = stderr
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with("ERROR:"))
        .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("yt-dlp завершился с ошибкой")
        .trim();
    let line = line.trim_start_matches("ERROR:").trim();
    let line = match line.find("]") {
        Some(i) if line.starts_with('[') => line[i + 1..].trim(),
        _ => line,
    };
    let mut msg: String = line.chars().take(300).collect();
    if msg.is_empty() {
        msg = "yt-dlp завершился с ошибкой".into();
    }
    msg
}

pub fn classify(stderr: &str) -> JobError {
    let s = stderr.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| s.contains(n));
    // Order matters: YouTube age/bot messages also mention cookies.
    let kind = if has(&["not a bot", "confirm you're not", "confirm you’re not"]) {
        ErrorKind::BotCheck
    } else if has(&[
        "cookies database",
        "failed to decrypt",
        "could not copy chrome cookie",
        "netscape format cookies",
        "unsupported browser",
        "cookies file",
    ]) {
        ErrorKind::Cookies
    } else if has(&["http error 429", "too many requests", "rate-limit", "rate limit"]) {
        ErrorKind::RateLimited
    } else if has(&["unable to download video data: http error 403"]) {
        // A single media URL can be unavailable even with a current extractor.
        ErrorKind::Unavailable
    } else if has(&[
        "unable to extract",
        "nsig extraction failed",
        "signature extraction failed",
        "please report this issue",
        "update to the latest version",
        "confirm you are on the latest version",
    ]) {
        ErrorKind::Outdated
    } else if has(&[
        "your age",
        "age-restricted",
        "inappropriate for some users",
        "members-only",
        "join this channel",
        "requires payment",
        "login required",
        "sign in",
    ]) {
        ErrorKind::AuthRequired
    } else if has(&[
        "video unavailable",
        "has been removed",
        "not available in your country",
        "geo restrict",
        "private video",
        "copyright",
        "this track is not available",
        "http error 404",
        "is not a valid url",
        "unsupported url",
    ]) {
        ErrorKind::Unavailable
    } else if has(&["requested format is not available", "no video formats", "no formats found"]) {
        ErrorKind::Format
    } else if has(&["no space left", "errno 28", "disk full"]) {
        ErrorKind::Disk
    } else if has(&[
        "timed out",
        "timeout",
        "unable to download webpage",
        "connection",
        "getaddrinfo",
        "name or service not known",
        "network is unreachable",
        "ssl",
        "remote end closed",
        "proxy",
        "errno 11001",
        "temporary failure",
        "http error 5",
    ]) {
        ErrorKind::Network
    } else {
        ErrorKind::Unknown
    };
    JobError::new(kind, error_line(stderr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_duration_rejects_short_clips_and_allows_small_drift() {
        assert!(!preview_duration_ok(Some(180.0), 0.0));
        assert!(!preview_duration_ok(Some(180.0), 30.0));
        assert!(preview_duration_ok(Some(180.0), 186.0));
        assert!(!preview_duration_ok(Some(35.0), 29.0));
        assert!(preview_duration_ok(Some(35.0), 33.0));
        assert!(preview_duration_ok(None, 120.0));
    }

    #[test]
    fn encodes_search_queries() {
        assert_eq!(
            encode_query("Daft Punk - Get Lucky & More"),
            "Daft%20Punk%20-%20Get%20Lucky%20%26%20More"
        );
        assert_eq!(encode_query("кино"), "%D0%BA%D0%B8%D0%BD%D0%BE");
    }

    #[test]
    fn parses_bandcamp_autocomplete_tracks_and_fixes_duplicated_urls() {
        let body = serde_json::json!({
            "results": [
                {
                    "type": "a",
                    "url": "https://artist.bandcamp.com/album/demo"
                },
                {
                    "type": "t",
                    "url": "https://artist.bandcamp.comhttps://artist.bandcamp.com/track/song?search_item_id=1"
                },
                {
                    "type": "t",
                    "url": "https://artist.bandcamp.com/track/song"
                },
                {
                    "type": "t",
                    "url": "https://example.com/track/other"
                }
            ]
        });
        assert_eq!(
            parse_bandcamp_autocomplete(&body, 5),
            vec!["https://artist.bandcamp.com/track/song"]
        );
    }

    #[test]
    fn bandcamp_requires_matching_full_duration_and_non_preview_formats() {
        let target = super::super::Target {
            title: "Song",
            artist: "Artist",
            duration_secs: Some(200),
        };
        let short = Candidate {
            url: "https://artist.bandcamp.com/track/song".into(),
            title: "Song".into(),
            uploader: "Artist".into(),
            duration_secs: Some(90.0),
        };
        let missing = Candidate { duration_secs: None, ..short.clone() };
        let full = Candidate { duration_secs: Some(202.0), ..short.clone() };
        assert!(!is_bandcamp_full_candidate(&target, &short));
        assert!(!is_bandcamp_full_candidate(&target, &missing));
        assert!(is_bandcamp_full_candidate(&target, &full));

        let preview_entry = serde_json::json!({
            "formats": [{"format_id": "mp3-preview", "format_note": "preview"}]
        });
        let full_entry = serde_json::json!({
            "formats": [{"format_id": "mp3-128"}]
        });
        assert!(is_preview_entry(&preview_entry));
        assert!(!is_preview_entry(&full_entry));
    }

    #[test]
    fn builds_bilibili_url_and_reads_ytm_artists_array() {
        let v = serde_json::json!({
            "ie_key": "BiliBili",
            "id": "BV1xx411c7mD",
            "title": "Song",
            "artists": ["Main Artist", "Guest"]
        });
        let c = entry_to_candidate(&v).unwrap();
        assert_eq!(c.url, "https://www.bilibili.com/video/BV1xx411c7mD");
        assert_eq!(c.uploader, "Main Artist");
    }

    #[test]
    fn classifies_common_failures() {
        let k = |s: &str| classify(s).kind;
        assert_eq!(
            k("ERROR: [youtube] abc: Sign in to confirm you’re not a bot. Use --cookies"),
            ErrorKind::BotCheck
        );
        assert_eq!(
            k("ERROR: [youtube] abc: Sign in to confirm your age. This video may be inappropriate"),
            ErrorKind::AuthRequired
        );
        assert_eq!(k("ERROR: [youtube] abc: Video unavailable"), ErrorKind::Unavailable);
        assert_eq!(
            k("ERROR: Unable to download webpage: <urlopen error [Errno 11001] getaddrinfo failed>"),
            ErrorKind::Network
        );
        assert_eq!(k("ERROR: HTTP Error 429: Too Many Requests"), ErrorKind::RateLimited);
        assert_eq!(
            k("ERROR: Could not find firefox cookies database in C:\\..."),
            ErrorKind::Cookies
        );
        let warning = "WARNING: nsig extraction failed\n";
        assert_eq!(
            k(&format!("{warning}ERROR: unable to download video data: HTTP Error 403: Forbidden")),
            ErrorKind::Unavailable
        );
        assert_eq!(k(&format!("{warning}ERROR: HTTP Error 429")), ErrorKind::RateLimited);
        assert_eq!(k("ERROR: something odd"), ErrorKind::Unknown);
    }

    #[test]
    fn error_line_strips_prefixes() {
        assert_eq!(
            error_line("WARNING: x\nERROR: [youtube] abc123: Video unavailable\n"),
            "abc123: Video unavailable"
        );
    }

    #[test]
    fn parses_progress_lines() {
        let p = parse_progress("[lfm-progress]512|1024|NA|2048.5|3").unwrap();
        assert_eq!(p.fraction, Some(0.5));
        assert_eq!(p.eta_secs, Some(3));
        let p = parse_progress("[lfm-progress]512|NA|2048|NA|NA").unwrap();
        assert_eq!(p.fraction, Some(0.25));
        assert!(p.speed_bps.is_none());
        assert_eq!(parse_progress("[lfm-progress]512|0|2048|NA|NA").unwrap().fraction, Some(0.25));
        assert_eq!(parse_progress("[lfm-progress]512|NA|NA|NA|NA").unwrap().fraction, None);
        assert!(parse_progress("[download] 50%").is_none());
    }

    #[test]
    fn splits_video_titles() {
        assert_eq!(
            split_artist_title("Daft Punk - Get Lucky (Official Audio) ft. Pharrell"),
            Some(("Daft Punk".into(), "Get Lucky ft. Pharrell".into()))
        );
        assert_eq!(strip_video_noise("Song [Lyrics] (Remix)"), "Song (Remix)");
        assert!(split_artist_title("Just a title").is_none());
    }
}

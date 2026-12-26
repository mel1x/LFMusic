use super::{DeezerArtistRef, client, deezer_retry_json, normalize,
    send_throttled, strip_title_noise, title_match_key};
use crate::{LibraryState, SettingsState, library::{CreditTarget, split_artists}, settings};
use serde::Deserialize;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use tauri::{AppHandle, Emitter, Manager};

pub(super) fn names(main: &DeezerArtistRef, others: &[DeezerArtistRef]) -> Vec<String> {
    let mut names = Vec::new();
    for artist in std::iter::once(main).chain(others) {
        // Deezer lists some Mzlff collaborations under the alternate artist profile.
        let name = match artist.id {
            136391862 => "Mzlff",
            _ => artist.name.trim(),
        };
        if !name.is_empty() && !names.iter().any(|n: &String| n.to_lowercase() == name.to_lowercase()) {
            names.push(name.to_owned());
        }
    }
    names
}

#[derive(Deserialize)]
struct Hit {
    id: u64,
    artist: DeezerArtistRef,
    title: String,
    duration: u32,
    #[serde(default)]
    contributors: Vec<DeezerArtistRef>,
}

fn matches(track: &CreditTarget, hit: &Hit) -> bool {
    let key = title_match_key(&track.title);
    !key.is_empty() && title_match_key(&hit.title) == key
        && track.duration.is_some_and(|d| d > 0.0 && (d - hit.duration as f64).abs() <= 3.0)
}

fn complete(local: &[String], hit: &Hit, separator: &str) -> Option<String> {
    let credits = names(&hit.artist, &hit.contributors);
    let mut merged = local.to_vec();
    if !local.iter().all(|a| credits.iter().any(|b| normalize(a) == normalize(b))) {
        return None;
    }
    for name in credits {
        if !merged.iter().any(|a| normalize(a) == normalize(&name)) {
            merged.push(name);
        }
    }
    (merged.len() > local.len()).then(|| merged.join(separator))
}

type Catalogs = HashMap<String, OnceLock<Vec<Hit>>>;

fn catalogs_for(tracks: &[CreditTarget], separators: &[String]) -> Catalogs {
    let mut counts = HashMap::new();
    for track in tracks {
        if let Some(first) = split_artists(&track.artist, separators).first() {
            *counts.entry(first.to_lowercase()).or_insert(0) += 1;
        }
    }
    counts.into_iter().filter(|(_, count)| *count >= 4)
        .map(|(name, _)| (name, OnceLock::new())).collect()
}

fn artist_hits(name: &str) -> Option<Vec<Hit>> {
    let artist = super::deezer_search_artists(None, client(), name, 5).ok()?
        .into_iter().find(|a| a.name.to_lowercase() == name.to_lowercase())?;
    let url = format!("https://api.deezer.com/artist/{}/top", artist.id);
    let page = deezer_retry_json::<Hit>(None, || client().get(&url).query(&[("limit", 100)])).ok()??;
    Some(page.data)
}

fn lookup_cached(track: &CreditTarget, separators: &[String], catalogs: &Catalogs) -> Result<Option<String>, String> {
    let local = split_artists(&track.artist, separators);
    let Some(first) = local.first() else { return Ok(None) };
    if !track.duration.is_some_and(|d| d > 0.0) { return Ok(None) }
    if let Some(slot) = catalogs.get(&first.to_lowercase()) {
        let hits = slot.get_or_init(|| artist_hits(first).unwrap_or_default());
        let mut candidates = hits.iter().filter(|h| !h.contributors.is_empty()
            && normalize(&h.artist.name) == normalize(first) && matches(track, h));
        // Use individual search for ambiguous versions and missing catalog entries.
        if let Some(hit) = candidates.next() && candidates.next().is_none() {
            return Ok(complete(&local, hit, &separators[0]));
        }
    }
    lookup(track, separators)
}

fn lookup(track: &CreditTarget, separators: &[String]) -> Result<Option<String>, String> {
    let local = split_artists(&track.artist, separators);
    let Some(first) = local.first() else { return Ok(None) };
    // Quoted field queries can miss exact titles, especially in Cyrillic.
    let query = format!("{} {}", first, strip_title_noise(&track.title).trim());
    let page = deezer_retry_json::<Hit>(None, || {
        client().get("https://api.deezer.com/search/track").query(&[("q", query.as_str()), ("limit", "10")])
    })?.ok_or("Deezer search failed")?;
    let Some(mut hit) = page.data.into_iter().filter(|h| matches(track, h))
        .min_by_key(|h| (normalize(&h.artist.name) != normalize(first),
            (track.duration.unwrap_or_default() - h.duration as f64).abs() as u32))
    else { return Ok(None) };
    if hit.contributors.is_empty() {
        hit = send_throttled(client().get(format!("https://api.deezer.com/track/{}", hit.id)), "api.deezer.com")?
            .error_for_status().and_then(|r| r.json()).map_err(|e| e.to_string())?;
    }
    if !matches(track, &hit) { return Ok(None) }
    Ok(complete(&local, &hit, &separators[0]))
}

static GENERATION: AtomicUsize = AtomicUsize::new(0);

pub fn start(app: &AppHandle, reset_if_disabled: bool) -> Result<(), String> {
    if cfg!(target_os = "android") { return Ok(()) }
    let state = app.state::<SettingsState>();
    let enabled = settings::option_bool(&state.lock()?.0, "external_complete_artists", false);
    if !enabled && !reset_if_disabled { return Ok(()) }
    let id = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    crate::report_credits_progress(app, 0, 0);
    let app = app.clone();
    std::thread::Builder::new().name("artist-credits".into()).spawn(move || {
        if let Err(error) = run(&app, id, enabled) {
            if GENERATION.load(Ordering::SeqCst) == id {
                crate::report_credits_progress(&app, 0, 0);
            }
            eprintln!("Artist credits: {error}");
        }
    }).map_err(|e| e.to_string())?;
    Ok(())
}

fn run(app: &AppHandle, id: usize, enabled: bool) -> Result<(), String> {
    let current = || GENERATION.load(Ordering::SeqCst) == id;
    let separators = settings::get_artist_separators(&app.state::<SettingsState>());
    let state = app.state::<LibraryState>();
    let notify = |changes: Vec<(String, String)>| {
        if !changes.is_empty() {
            let _ = app.emit("artist_credits_updated", changes);
        }
    };
    let tracks = {
        let mut library = state.lock()?;
        if !current() { return Ok(()) }
        if !enabled {
            notify(library.reset_credits(&separators)?);
            return Ok(());
        }
        library.pending_credits().map_err(|e| e.to_string())?
    };
    let mut failures = 0;
    let total = tracks.len();
    if total == 0 || !current() { return Ok(()) }
    crate::report_credits_progress(app, 0, total);
    let catalogs = catalogs_for(&tracks, &separators);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(4)
        .thread_name(|i| format!("credit-lookup-{i}")).build().map_err(|e| e.to_string())?;
    let completed = AtomicUsize::new(0);
    let mut tracks = tracks.into_iter();
    while current() && tracks.len() > 0 {
        let chunk: Vec<_> = tracks.by_ref().take(16).collect();
        let results: Vec<_> = pool.install(|| chunk.into_par_iter().map(|track| {
            if !current() { return Err("Cancelled".to_string()) }
            let result = lookup_cached(&track, &separators, &catalogs);
            let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
            if current() && done < total { crate::report_credits_progress(app, done, total); }
            result.map(|artist| (track, artist))
        }).collect());
        if !current() { return Ok(()) }
        let mut batch = Vec::new();
        for result in results {
            match result {
                Ok(entry) => {
                    failures = 0;
                    batch.push(entry);
                }
                Err(_) => failures += 1,
            }
        }
        if !batch.is_empty() {
            let mut library = state.lock()?;
            if !current() { return Ok(()) }
            let changes = library.apply_credits(&batch, &separators)?;
            drop(library);
            notify(changes);
        }
        if failures >= 3 { break }
    }
    if current() {
        if failures >= 3 {
            crate::report_credits_progress(app, 0, 0);
        } else {
            crate::report_credits_progress(app, total, total);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn live_artist_credits() {
        let track = CreditTarget {
            path: String::new(), title: "Instant Crush".into(), artist: "Daft Punk".into(),
            duration: Some(337.0), modified: 0,
        };
        let result = lookup(&track, &[", ".into()]).unwrap().unwrap();
        assert!(result.contains("Julian Casablancas"));
        let single = CreditTarget {
            path: String::new(), title: "За своих".into(), artist: "Batyaoffc".into(),
            duration: Some(191.802), modified: 0,
        };
        assert_eq!(lookup(&single, &["; ".into()]).unwrap().as_deref(), Some("Batyaoffc; Mzlff"));
        let solo = CreditTarget { title: "За своих (Solo Edit)".into(), duration: Some(73.0), ..single };
        assert_eq!(lookup(&solo, &["; ".into()]).unwrap(), None);
    }

    #[test]
    #[ignore]
    fn live_catalog_speed() {
        let tracks: Vec<_> = artist_hits("Daft Punk").unwrap().into_iter().take(8).map(|h| CreditTarget {
            path: String::new(), artist: h.artist.name, title: h.title, modified: 0,
            duration: Some(h.duration as f64),
        }).collect();
        assert_eq!(tracks.len(), 8);
        let separators = vec!["; ".to_string()];
        let start = std::time::Instant::now();
        let baseline: Vec<_> = tracks.iter().map(|t| lookup(t, &separators).unwrap()).collect();
        let elapsed = start.elapsed();
        let start = std::time::Instant::now();
        let catalogs = catalogs_for(&tracks, &separators);
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        let actual: Vec<_> = pool.install(|| tracks.par_iter()
            .map(|t| lookup_cached(t, &separators, &catalogs).unwrap()).collect());
        println!("8 tracks: sequential {elapsed:?}, shared catalog {:?}", start.elapsed());
        assert_eq!(actual, baseline);
    }

    #[test]
    fn preserves_local_order_and_rejects_unrelated_credits() {
        let hit: Hit = serde_json::from_str(r#"{
            "id":1,"title":"Song","duration":180,"artist":{"id":1,"name":"A"},
            "contributors":[{"id":1,"name":"A"},{"id":2,"name":"B"},{"id":3,"name":"C"}]
        }"#).unwrap();
        assert_eq!(names(&hit.artist, &hit.contributors), ["A", "B", "C"]);
        assert_eq!(complete(&["b".into(), "A".into()], &hit, "; ").as_deref(), Some("b; A; C"));
        assert_eq!(complete(&["Other".into()], &hit, ", "), None);
    }
}

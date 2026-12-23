//! Short, bounded catalog queries for the downloads page. Cache only public metadata.
use super::{
    DeezerRelease, ExternalSearchAlbum, ExternalSearchArtist, ExternalSearchTrack,
    artist_top_tracks, client, deezer_retry_json, deezer_search_artists, normalize, pick_image,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Serialize)]
pub struct Release {
    #[serde(flatten)]
    pub album: ExternalSearchAlbum,
    pub release_date: String,
}

#[derive(Clone, Default, Serialize)]
pub struct ArtistDiscovery {
    pub artist: Option<ExternalSearchArtist>,
    pub releases: Vec<Release>,
    pub tracks: Vec<ExternalSearchTrack>,
    pub related: Vec<ExternalSearchArtist>,
    pub partial: bool,
}

type Cache<T> = OnceLock<Mutex<HashMap<String, (Instant, T)>>>;

fn cached<T: Clone>(
    cache: &Cache<T>,
    key: String,
    fetch: impl FnOnce() -> Result<T, String>,
    complete: impl FnOnce(&T) -> bool,
) -> Result<T, String> {
    let store = cache.get_or_init(Mutex::default);
    {
        let mut map = store.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, (time, _)| time.elapsed() < Duration::from_secs(3600));
        if let Some((_, value)) = map.get(&key) {
            return Ok(value.clone());
        }
    }
    let value = fetch()?;
    if complete(&value) {
        let mut map = store.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= 48
            && let Some(oldest) = map.iter().min_by_key(|(_, (time, _))| *time).map(|(k, _)| k.clone())
        {
            map.remove(&oldest);
        }
        map.insert(key, (Instant::now(), value.clone()));
    }
    Ok(value)
}

pub fn top_tracks(id: u64) -> Result<Vec<ExternalSearchTrack>, String> {
    static TOP: Cache<Vec<ExternalSearchTrack>> = OnceLock::new();
    cached(&TOP, id.to_string(), || artist_top_tracks(id), |_| true)
}

fn page<T: serde::de::DeserializeOwned>(id: u64, resource: &str, limit: u32) -> Result<Vec<T>, String> {
    let url = format!("https://api.deezer.com/artist/{id}/{resource}");
    let page = deezer_retry_json::<T>(None, || client().get(&url).query(&[("limit", limit)]))?
        .ok_or_else(|| "Deezer HTTP error".to_string())?;
    Ok(page.data)
}

fn latest(artist: &ExternalSearchArtist, mut albums: Vec<DeezerRelease>) -> Vec<Release> {
    // Albums and singles arrive in separate groups, not chronological order.
    albums.sort_by(|a, b| b.release_date.cmp(&a.release_date));
    let mut seen = HashSet::new();
    albums.into_iter().filter_map(|album| {
        let date = album.release_date?;
        if date.len() != 10 || date.starts_with("0000") || !seen.insert(album.id) {
            return None;
        }
        Some(Release {
            album: ExternalSearchAlbum {
                id: album.id,
                title: album.title,
                artist: artist.name.clone(),
                artist_id: Some(artist.id),
                cover_url: pick_image(&[album.cover_big, album.cover_medium, album.cover_xl]),
                nb_tracks: album.nb_tracks,
                source: "Deezer".into(),
            },
            release_date: date,
        })
    }).take(12).collect()
}

fn related(id: u64) -> Result<Vec<ExternalSearchArtist>, String> {
    #[derive(Deserialize)]
    struct Hit {
        id: u64,
        name: String,
        picture_medium: Option<String>,
        picture_big: Option<String>,
    }
    Ok(page::<Hit>(id, "related", 12)?.into_iter().map(|hit| ExternalSearchArtist {
        id: hit.id,
        name: hit.name,
        picture_url: pick_image(&[hit.picture_medium, hit.picture_big]),
        source: "Deezer".into(),
    }).collect())
}

pub fn for_artist(name: &str) -> Result<ArtistDiscovery, String> {
    static ARTISTS: Cache<ArtistDiscovery> = OnceLock::new();
    let key = normalize(name);
    if key.is_empty() || name.len() > 256 {
        return Ok(ArtistDiscovery::default());
    }
    cached(&ARTISTS, key.clone(), || {
        let hits = deezer_search_artists(None, client(), name, 6)?;
        let Some(artist) = hits.into_iter().find(|a| normalize(&a.name) == key) else {
            return Ok(ArtistDiscovery::default());
        };
        let albums = page(artist.id, "albums", 500);
        let tracks = top_tracks(artist.id);
        let similar = related(artist.id);
        let partial = albums.is_err() || tracks.is_err() || similar.is_err();
        Ok(ArtistDiscovery {
            releases: latest(&artist, albums.unwrap_or_default()),
            tracks: tracks.unwrap_or_default(),
            related: similar.unwrap_or_default(),
            artist: Some(artist),
            partial,
        })
    }, |result| !result.partial)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_release_types_and_skips_duplicates_and_missing_dates() {
        let artist = ExternalSearchArtist { id: 8, name: "Artist".into(), picture_url: None, source: "Deezer".into() };
        let hits = serde_json::from_str(r#"[
            {"id":1,"title":"LP","release_date":"2023-01-02"},
            {"id":2,"title":"Single","release_date":"2025-01-02"},
            {"id":2,"title":"Single","release_date":"2025-01-02"},
            {"id":3,"title":"Unknown"}
        ]"#).unwrap();
        let releases = latest(&artist, hits);
        assert_eq!(releases.len(), 2);
        assert_eq!(releases[0].album.id, 2);
        assert_eq!(releases[1].album.artist_id, Some(8));
    }

    #[test]
    #[ignore]
    fn live_discovery() {
        let result = for_artist("Kevin MacLeod").unwrap();
        assert!(!result.releases.is_empty());
        assert!(!result.tracks.is_empty());
        assert!(!result.related.is_empty());
        let related_tracks = top_tracks(result.related[0].id).unwrap();
        assert!(!related_tracks.is_empty());
        println!("releases {}, tracks {}, related {}, similar tracks {}",
            result.releases.len(), result.tracks.len(), result.related.len(), related_tracks.len());
    }
}

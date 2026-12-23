//! Picks the search hit that really is the requested track, scored by title, artist, duration and
//! version keywords.

/// One search hit, normalized across sources.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub url: String,
    pub title: String,
    /// Channel / uploader name.
    pub uploader: String,
    pub duration_secs: Option<f64>,
}

/// What we are looking for (from the catalog).
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub duration_secs: Option<u32>,
}

pub const MIN_ACCEPTABLE_SCORE: i32 = 40;

const UNWANTED: &[&str] = &[
    "live", "cover", "karaoke", "instrumental", "remix", "sped up", "speed up", "slowed",
    "reverb", "nightcore", "8d", "1 hour", "10 hours", "loop", "reaction", "tutorial",
    "lesson", "acapella", "a cappella", "bass boosted", "piano version", "minus", "минус",
    "кавер", "караоке", "concert", "концерт", "ремикс", "acoustic", "акустика", "spedup",
];

/// Lowercased words of letters/digits only.
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars().flat_map(char::to_lowercase) {
        if ch.is_alphanumeric() {
            cur.push(ch);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Space-joined normalized form, padded so `contains(" word ")` matches whole words.
fn padded(s: &str) -> String {
    format!(" {} ", words(s).join(" "))
}

/// Omit parenthesized versions and featured artists when matching the base title.
fn core_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut depth = 0i32;
    for ch in title.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let lower = out.to_lowercase();
    let cut = [" feat.", " feat ", " ft.", " ft "]
        .iter()
        .filter_map(|m| lower.find(m))
        .min();
    lower[..cut.unwrap_or(lower.len())].to_string()
}

/// First credited artist ("A, B & C feat. D" -> "A").
fn primary_artist(artist: &str) -> String {
    let lower = artist.to_lowercase();
    let cut = [",", " & ", " feat", " ft.", " x ", ";", " и "]
        .iter()
        .filter_map(|m| lower.find(m))
        .min();
    lower[..cut.unwrap_or(lower.len())].trim().to_string()
}

pub fn score(target: &Target, c: &Candidate) -> i32 {
    let cand_title = padded(&c.title);
    let uploader = padded(&c.uploader);
    let mut s = 0i32;

    let core = core_title(target.title);
    let mut title_words = words(&core);
    if title_words.is_empty() {
        title_words = words(target.title);
    }
    if !title_words.is_empty() {
        let hit = title_words
            .iter()
            .filter(|w| cand_title.contains(&format!(" {} ", w)))
            .count();
        let coverage = hit as f64 / title_words.len() as f64;
        s += (coverage * 35.0).round() as i32;
        if coverage < 0.75 {
            return 0;
        }
    }

    let artist_words = words(&primary_artist(target.artist));
    if !artist_words.is_empty() {
        let artist_phrase = format!(" {} ", artist_words.join(" "));
        let compact = artist_words.concat();
        let channel = uploader.split_whitespace().collect::<String>();
        let channel_match = uploader.contains(&artist_phrase)
            || ["", "vevo", "official", "topic", "music"].iter().any(|suffix| channel == format!("{compact}{suffix}"));
        if !channel_match && !cand_title.contains(&artist_phrase) {
            return 0;
        }
        s += 20;
        if channel_match && uploader.contains(" topic ") {
            s += 15;
        } else if channel_match {
            s += 5;
        }
    }

    if let (Some(want), Some(got)) = (target.duration_secs, c.duration_secs) {
        let diff = (want as f64 - got).abs();
        s += match diff {
            d if d <= 2.0 => 30,
            d if d <= 5.0 => 22,
            d if d <= 10.0 => 10,
            d if d <= 20.0 => 0,
            d if d <= 40.0 => -20,
            _ => return 0,
        };
    }

    let wanted_title = padded(target.title);
    let artist = padded(target.artist);
    // A close duration must not make an explicitly different version acceptable.
    for marker in UNWANTED {
        let m = format!(" {} ", marker);
        if cand_title.contains(&m) && !wanted_title.contains(&m) && !artist.contains(&m) {
            return 0;
        }
    }
    // Require explicit version tags, but allow ordinary titles like "Live Forever".
    let base = padded(&core);
    for marker in ["remix", "live", "instrumental", "acoustic", "karaoke", "slowed", "sped up"] {
        let m = format!(" {marker} ");
        if wanted_title.contains(&m) && !base.contains(&m) && !cand_title.contains(&m) {
            return 0;
        }
    }

    if cand_title.contains(" audio ") {
        s += 4;
    }
    s
}

/// Candidates sorted best-first, only those above the acceptance threshold.
pub fn rank<'a>(target: &Target, candidates: &'a [Candidate]) -> Vec<&'a Candidate> {
    let mut scored: Vec<(i32, usize, &Candidate)> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| (score(target, c), i, c))
        .filter(|(s, _, _)| *s >= MIN_ACCEPTABLE_SCORE)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(title: &str, uploader: &str, dur: f64) -> Candidate {
        Candidate {
            url: format!("https://x/{}", title),
            title: title.into(),
            uploader: uploader.into(),
            duration_secs: Some(dur),
        }
    }

    #[test]
    fn prefers_official_audio_with_matching_duration() {
        let t = Target { title: "Blinding Lights", artist: "The Weeknd", duration_secs: Some(200) };
        let list = vec![
            cand("The Weeknd - Blinding Lights (Live at the Grammys)", "The Weeknd", 260.0),
            cand("Blinding Lights (Sped Up)", "Some Edits", 160.0),
            cand("Blinding Lights", "The Weeknd - Topic", 201.0),
            cand("The Weeknd - Blinding Lights (Official Video)", "TheWeekndVEVO", 263.0),
        ];
        let ranked = rank(&t, &list);
        assert_eq!(ranked[0].uploader, "The Weeknd - Topic");
        assert!(ranked.iter().all(|c| !c.title.contains("Sped Up")));
    }

    #[test]
    fn requested_remix_is_not_penalized() {
        let t = Target { title: "Song (Remix)", artist: "Artist", duration_secs: Some(180) };
        let remix = cand("Artist - Song (Remix)", "Artist", 181.0);
        assert!(score(&t, &remix) > 40);
    }

    #[test]
    fn rejects_other_versions_even_with_close_duration() {
        let t = Target { title: "Blinding Lights", artist: "The Weeknd", duration_secs: Some(200) };
        let remix = cand("Blinding Lights - The Weeknd (SPARKZ Remix)", "SPARKZ", 204.9);
        assert!(rank(&t, &[remix]).is_empty());
    }

    #[test]
    fn exact_duration_cannot_override_a_wrong_recording() {
        let t = Target { title: "Intro", artist: "The xx", duration_secs: Some(128) };
        let list = [
            cand("Intro", "Another Artist - Topic", 128.0),
            cand("The xx - Intro (Remix)", "The xx - Topic", 128.0),
            cand("Intro (Live)", "The xx", 128.0),
            cand("The xx - Intro (кавер)", "Covers", 128.0),
            cand("Intro", "The xx - Topic", 240.0),
        ];
        assert!(rank(&t, &list).is_empty());
        assert_eq!(rank(&t, &[cand("Intro", "ThexxVEVO", 128.0)]).len(), 1);
    }

    #[test]
    fn explicit_version_and_unicode_case_mapping() {
        let t = Target { title: "İz (Remix)", artist: "İpek, Duo", duration_secs: Some(120) };
        let list = [cand("İz", "İpek - Topic", 120.0), cand("İz (Remix)", "İpek", 122.0)];
        let hits = rank(&t, &list);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "İz (Remix)");
    }

    #[test]
    fn rejects_unrelated_hits() {
        let t = Target { title: "Intro", artist: "The xx", duration_secs: Some(128) };
        let list = vec![cand("Best Intro Music 1 Hour", "Loops", 3600.0)];
        assert!(rank(&t, &list).is_empty());
    }

    #[test]
    fn feat_suffix_and_cyrillic() {
        let t = Target { title: "Город (feat. Кто-то)", artist: "Сплин, Другой", duration_secs: Some(240) };
        let c = cand("Сплин — Город", "Сплин - Topic", 241.0);
        assert!(score(&t, &c) > 60);
    }

    #[test]
    fn works_without_known_duration() {
        let t = Target { title: "Numb", artist: "Linkin Park", duration_secs: None };
        let c = Candidate { url: "u".into(), title: "Numb".into(), uploader: "Linkin Park - Topic".into(), duration_secs: None };
        assert!(score(&t, &c) >= 50);
    }
}

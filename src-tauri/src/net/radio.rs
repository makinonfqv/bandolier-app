//! Radios por Internet: directorio comunitario radio-browser.info y favoritos.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::http::agent;
use crate::library::Track;

const API: &str = "https://all.api.radio-browser.info/json";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Station {
    pub uuid: String,
    pub name: String,
    pub url: String,
    pub favicon: String,
    pub country: String,
    pub country_code: String,
    pub codec: String,
    pub bitrate: u32,
    pub tags: String,
    pub homepage: String,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

fn from_api(v: &Value) -> Option<Station> {
    let url = Some(s(v, "url_resolved")).filter(|u| !u.is_empty()).unwrap_or_else(|| s(v, "url"));
    if url.is_empty() {
        return None;
    }
    Some(Station {
        uuid: s(v, "stationuuid"),
        name: s(v, "name"),
        url,
        favicon: s(v, "favicon"),
        country: s(v, "country"),
        country_code: s(v, "countrycode"),
        codec: s(v, "codec").to_ascii_uppercase(),
        bitrate: v.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0) as u32,
        tags: s(v, "tags"),
        homepage: s(v, "homepage"),
    })
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `query`: texto libre (nombre); `tag`: género; `country`: código ISO de 2 letras.
pub fn search(query: &str, tag: &str, country: &str) -> Result<Vec<Station>> {
    let mut url = format!("{API}/stations/search?limit=80&hidebroken=true&order=votes&reverse=true");
    if !query.trim().is_empty() {
        url += &format!("&name={}", enc(query.trim()));
    }
    if !tag.trim().is_empty() {
        url += &format!("&tag={}&tagExact=false", enc(tag.trim()));
    }
    if !country.trim().is_empty() {
        url += &format!("&countrycode={}", enc(country.trim()));
    }
    let text = agent().get(&url).call().map_err(|e| anyhow!("radio-browser: {e}"))?.into_string()?;
    let list: Vec<Value> = serde_json::from_str(&text)?;
    let mut out: Vec<Station> = list.iter().filter_map(from_api).collect();
    // Las emisoras repetidas (mismo nombre y flujo) se muestran una vez.
    let mut seen = std::collections::HashSet::new();
    out.retain(|st| seen.insert((st.name.to_lowercase(), st.url.clone())));
    Ok(out)
}

/// Avisa al directorio que se escuchó la emisora (así ordena por popularidad).
pub fn count_click(uuid: &str) {
    if uuid.is_empty() {
        return;
    }
    let url = format!("{API}/url/{}", enc(uuid));
    std::thread::spawn(move || {
        let _ = agent().get(&url).call();
    });
}

pub fn to_track(st: &Station) -> Track {
    Track {
        id: format!("radio:{}", if st.uuid.is_empty() { crate::library::stable_hash(&st.url) } else { st.uuid.clone() }),
        path: st.url.clone(),
        folder: String::new(),
        title: st.name.clone(),
        artist: if st.country.is_empty() { "Radio por Internet".into() } else { st.country.clone() },
        album_artist: String::new(),
        album: "Radio".into(),
        year: None,
        track_number: None,
        disc_number: None,
        genre: (!st.tags.is_empty()).then(|| st.tags.split(',').next().unwrap_or("").to_string()),
        duration: 0.0,
        sample_rate: 0,
        bit_depth: None,
        channels: 2,
        bitrate: (st.bitrate > 0).then_some(st.bitrate),
        codec: if st.codec.is_empty() || st.codec == "UNKNOWN" { "RADIO".into() } else { st.codec.clone() },
        lossless: st.codec == "FLAC",
        rg_track_gain: None,
        rg_track_peak: None,
        rg_album_gain: None,
        rg_album_peak: None,
        cover: (!st.favicon.is_empty()).then(|| st.favicon.clone()),
        mtime: 0,
        start: None,
        end: None,
    }
}

pub fn favorites_path(data_dir: &Path) -> PathBuf {
    data_dir.join("radios.json")
}

pub fn load_favorites(data_dir: &Path) -> Vec<Station> {
    std::fs::read(favorites_path(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_favorites(data_dir: &Path, list: &[Station]) {
    if let Ok(json) = serde_json::to_vec_pretty(list) {
        let _ = std::fs::write(favorites_path(data_dir), json);
    }
}

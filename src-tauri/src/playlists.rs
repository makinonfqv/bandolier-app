//! Listas de reproducción: `playlists.json` en la carpeta de datos e
//! importación/exportación M3U / M3U8.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::library::{stable_hash, Library};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    /// Ids de pistas de la biblioteca, en orden (pueden repetirse).
    pub tracks: Vec<String>,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("playlists.json")
}

pub fn load(data_dir: &Path) -> Vec<Playlist> {
    fs::read(file(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(data_dir: &Path, list: &[Playlist]) -> std::io::Result<()> {
    let tmp = file(data_dir).with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(list).unwrap_or_default())?;
    fs::rename(&tmp, file(data_dir))
}

pub fn new_id() -> String {
    format!("pl{:08x}{:08x}", rand::random::<u32>(), rand::random::<u32>())
}

fn norm(p: &str) -> String {
    p.replace('\\', "/").to_lowercase()
}

/// Lee un M3U/M3U8 y busca cada entrada en la biblioteca. Devuelve los ids
/// encontrados y cuántas entradas no estaban.
pub fn import_m3u(path: &Path, lib: &Library) -> (Vec<String>, usize) {
    let bytes = fs::read(path).unwrap_or_default();
    let text = match String::from_utf8(bytes.clone()) {
        Ok(t) => t,
        // .m3u clásico en Latin-1
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    };
    let base = path.parent().unwrap_or(Path::new("."));
    let by_path: HashMap<String, &str> =
        lib.data.tracks.iter().filter(|t| t.start.is_none()).map(|t| (norm(&t.path), t.id.as_str())).collect();
    let mut by_name: HashMap<String, Vec<&str>> = HashMap::new();
    for t in &lib.data.tracks {
        if let Some(n) = Path::new(&t.path).file_name() {
            by_name.entry(n.to_string_lossy().to_lowercase()).or_default().push(&t.id);
        }
    }
    let (mut ids, mut missing) = (Vec::new(), 0);
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let entry = line.strip_prefix("file://").map(|s| percent_decode(s)).unwrap_or_else(|| line.to_string());
        let p = PathBuf::from(entry.replace('\\', std::path::MAIN_SEPARATOR_STR));
        let full = if p.is_absolute() || entry.starts_with('/') || entry.get(1..2) == Some(":") { p } else { base.join(p) };
        let key = norm(&full.to_string_lossy().replace("/./", "/"));
        let id = by_path
            .get(&key)
            .map(|s| s.to_string())
            .or_else(|| {
                let canon = fs::canonicalize(&full).ok()?;
                let h = stable_hash(&canon.to_string_lossy());
                lib.track(&h).map(|t| t.id.clone())
            })
            .or_else(|| {
                let name = Path::new(&entry.replace('\\', "/")).file_name()?.to_string_lossy().to_lowercase();
                match by_name.get(&name) {
                    Some(v) if v.len() == 1 => Some(v[0].to_string()),
                    _ => None,
                }
            });
        match id {
            Some(id) => ids.push(id),
            None => missing += 1,
        }
    }
    (ids, missing)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("x"), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    let decoded = String::from_utf8_lossy(&out).to_string();
    // file:///C:/... en Windows
    if decoded.len() > 3 && decoded.as_bytes()[0] == b'/' && decoded.as_bytes()[2] == b':' {
        decoded[1..].to_string()
    } else {
        decoded
    }
}

pub fn export_m3u8(pl: &Playlist, lib: &Library) -> String {
    let mut out = String::from("#EXTM3U\n");
    out.push_str(&format!("#PLAYLIST:{}\n", pl.name));
    for id in &pl.tracks {
        if let Some(t) = lib.track(id) {
            out.push_str(&format!("#EXTINF:{},{} - {}\n{}\n", t.duration.round() as i64, t.artist, t.title, t.path));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::percent_decode;
    #[test]
    fn decodifica_urls() {
        assert_eq!(percent_decode("/home/a%20b/%C3%B1.flac"), "/home/a b/ñ.flac");
        assert_eq!(percent_decode("/C:/M%C3%BAsica/x.mp3"), "C:/Música/x.mp3");
    }
}

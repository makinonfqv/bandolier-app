//! Biblioteca: escaneo de carpetas, lectura de metadatos (lofty), carátulas
//! en caché y persistencia en JSON.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

mod cue;
mod dsdmeta;

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "flac", "wav", "wave", "aif", "aiff", "aifc", "mp3", "m4a", "mp4", "aac", "alac", "ogg", "oga", "opus", "ape",
    "wv", "dsf", "dff",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub path: String,
    pub folder: String,
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub year: Option<u32>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub genre: Option<String>,
    pub duration: f64,
    pub sample_rate: u32,
    pub bit_depth: Option<u32>,
    pub channels: u32,
    pub bitrate: Option<u32>,
    pub codec: String,
    pub lossless: bool,
    pub rg_track_gain: Option<f32>,
    pub rg_track_peak: Option<f32>,
    pub rg_album_gain: Option<f32>,
    pub rg_album_peak: Option<f32>,
    /// Clave de la carátula en la caché (`covers/<clave>.jpg`).
    pub cover: Option<String>,
    pub mtime: u64,
    /// Pistas de una hoja CUE: inicio y fin dentro del archivo (segundos).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct LibraryData {
    pub folders: Vec<String>,
    pub tracks: Vec<Track>,
}

pub struct Library {
    pub data: LibraryData,
    data_file: PathBuf,
    pub cover_dir: PathBuf,
    by_id: HashMap<String, usize>,
}

/// FNV-1a de 64 bits: estable entre versiones (no como DefaultHasher).
pub fn stable_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

impl Library {
    pub fn load(data_dir: &Path, cache_dir: &Path) -> Self {
        let data_file = data_dir.join("library.json");
        let cover_dir = cache_dir.join("covers");
        let _ = fs::create_dir_all(&cover_dir);
        let data = fs::read(&data_file)
            .ok()
            .and_then(|b| serde_json::from_slice::<LibraryData>(&b).ok())
            .unwrap_or_default();
        let mut lib = Library { data, data_file, cover_dir, by_id: HashMap::new() };
        lib.reindex();
        lib
    }

    fn reindex(&mut self) {
        self.by_id = self.data.tracks.iter().enumerate().map(|(i, t)| (t.id.clone(), i)).collect();
    }

    pub fn save(&self) {
        if let Some(parent) = self.data_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_vec(&self.data) {
            let tmp = self.data_file.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &self.data_file);
            }
        }
    }

    pub fn track(&self, id: &str) -> Option<&Track> {
        self.by_id.get(id).map(|&i| &self.data.tracks[i])
    }

    pub fn replace_tracks(&mut self, tracks: Vec<Track>) {
        self.data.tracks = tracks;
        self.reindex();
    }
}

fn mtime_of(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Escanea las carpetas. Reutiliza las pistas sin cambios (misma fecha de
/// modificación) y lee en paralelo solo las nuevas o modificadas.
pub fn scan(
    folders: &[String],
    previous: &[Track],
    cover_dir: &Path,
    progress: impl Fn(usize, usize) + Sync,
) -> Vec<Track> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut cues: Vec<PathBuf> = Vec::new();
    for folder in folders {
        for entry in WalkDir::new(folder).follow_links(true).into_iter().filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy();
            if !entry.file_type().is_file() || name.starts_with("._") {
                continue;
            }
            if is_audio(entry.path()) {
                files.push(entry.into_path());
            } else if name.to_ascii_lowercase().ends_with(".cue") {
                cues.push(entry.into_path());
            }
        }
    }
    // Hojas CUE: sus archivos de audio se muestran como pistas, no enteros.
    let sheets: Vec<cue::Sheet> = cues.iter().filter_map(|c| cue::parse_file(c)).collect();
    let covered: std::collections::HashSet<PathBuf> =
        sheets.iter().flat_map(|s| s.files.iter().map(|f| f.path.clone())).collect();
    files.retain(|f| !covered.contains(f));
    let known: HashMap<&str, &Track> = previous.iter().map(|t| (t.path.as_str(), t)).collect();
    let total = files.len();
    let done = std::sync::atomic::AtomicUsize::new(0);

    let mut tracks: Vec<Track> = files
        .par_iter()
        .filter_map(|path| {
            let p = path.to_string_lossy().to_string();
            let mtime = mtime_of(path);
            let result = match known.get(p.as_str()) {
                Some(t) if t.mtime == mtime => Some((*t).clone()),
                _ => read_track(path, mtime, cover_dir),
            };
            let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if n % 25 == 0 || n == total {
                progress(n, total);
            }
            result
        })
        .collect();
    tracks.extend(sheets.par_iter().flat_map_iter(|s| cue::tracks(s, cover_dir)).collect::<Vec<_>>());

    // Carátulas: si una pista no tiene, toma la de otra pista del mismo álbum.
    let mut album_cover: HashMap<(String, String), String> = HashMap::new();
    for t in &tracks {
        if let Some(c) = &t.cover {
            album_cover.entry((t.folder.clone(), t.album.clone())).or_insert_with(|| c.clone());
        }
    }
    for t in tracks.iter_mut() {
        if t.cover.is_none() {
            t.cover = album_cover.get(&(t.folder.clone(), t.album.clone())).cloned();
        }
    }
    normalize_tags(&mut tracks);
    tracks.sort_by(|a, b| a.path.cmp(&b.path));
    tracks
}

/// Igual que en la versión macOS, corrige errores comunes de etiquetado sin tocar los archivos:
/// - títulos que repiten el número del archivo ("01 - Blackened" → "Blackened");
/// - álbumes donde todas las pistas traen el mismo número (se toma del nombre, "1-02 - …").
fn normalize_tags(tracks: &mut [Track]) {
    for t in tracks.iter_mut() {
        if let (Some((n, rest)), Some((_, file_n))) = (title_prefix(&t.title), file_numbers(&t.path)) {
            if n == file_n {
                t.title = rest;
            }
        }
    }
    let mut groups: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, t) in tracks.iter().enumerate() {
        groups.entry((t.album_artist.clone(), t.album.clone())).or_default().push(i);
    }
    for idx in groups.values().filter(|v| v.len() > 1) {
        let first = tracks[idx[0]].track_number;
        if idx.iter().all(|&i| tracks[i].track_number == first) {
            for &i in idx {
                if let Some((disc, n)) = file_numbers(&tracks[i].path) {
                    tracks[i].track_number = Some(n);
                    if disc.is_some() {
                        tracks[i].disc_number = disc;
                    }
                }
            }
        }
    }
}

fn take_digits(s: &str, max: usize) -> Option<(u32, &str)> {
    let n = s.chars().take_while(|c| c.is_ascii_digit()).count();
    if n == 0 || n > max {
        return None;
    }
    Some((s[..n].parse().ok()?, &s[n..]))
}

/// `^\s*(\d{1,3})\s*[-–.]\s+(.+)$`
fn title_prefix(title: &str) -> Option<(u32, String)> {
    let (n, rest) = take_digits(title.trim_start(), 3)?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('-').or_else(|| rest.strip_prefix('–')).or_else(|| rest.strip_prefix('.'))?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim();
    (!rest.is_empty()).then(|| (n, rest.to_string()))
}

/// Nombre de archivo "1-02 - Título" → (Some(1), 2); "07 Título" → (None, 7).
fn file_numbers(path: &str) -> Option<(Option<u32>, u32)> {
    let stem = Path::new(path).file_stem()?.to_str()?.trim_start();
    let sep_ok = |r: &str| {
        let r = r.trim_start_matches(|c: char| c.is_whitespace() && c != ' ');
        r.starts_with(['-', '–', '.', ' '])
    };
    if let Some((d, rest)) = take_digits(stem, 2) {
        if let Some(after) = rest.strip_prefix('-').or_else(|| rest.strip_prefix('.')) {
            if let Some((n, r2)) = take_digits(after, 3) {
                if sep_ok(r2) {
                    return Some((Some(d), n));
                }
            }
        }
    }
    let (n, rest) = take_digits(stem, 3)?;
    sep_ok(rest).then_some((None, n))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeros() {
        assert_eq!(file_numbers("/a/1-02 - Title.m4a"), Some((Some(1), 2)));
        assert_eq!(file_numbers("/a/07 Title.flac"), Some((None, 7)));
        assert_eq!(file_numbers("/a/Title.flac"), None);
        assert_eq!(title_prefix("01 - Blackened"), Some((1, "Blackened".into())));
        assert_eq!(title_prefix("1979"), None);
        assert_eq!(title_prefix("99 Luftballons"), None);
    }
}

fn parse_db(s: &str) -> Option<f32> {
    let cleaned: String = s
        .trim()
        .trim_end_matches("dB")
        .trim_end_matches("db")
        .trim()
        .replace(',', ".");
    cleaned.parse::<f32>().ok()
}

fn tag_f32(tag: &Tag, key: &ItemKey) -> Option<f32> {
    tag.get_string(key).and_then(parse_db)
}

pub fn read_track(path: &Path, mtime: u64, cover_dir: &Path) -> Option<Track> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "dsf" || ext == "dff" {
        return dsdmeta::read_dsd_track(path, mtime, cover_dir);
    }
    let tagged = Probe::open(path).ok()?.read().ok()?;
    let props = tagged.properties();
    let bit_depth = props.bit_depth().map(|b| b as u32);

    let (codec, lossless) = match tagged.file_type() {
        FileType::Flac => ("FLAC", true),
        FileType::Wav => ("WAV", true),
        FileType::Aiff => ("AIFF", true),
        FileType::Mpeg => ("MP3", false),
        FileType::Vorbis => ("OGG", false),
        FileType::Opus => ("OPUS", false),
        FileType::Mp4 => {
            // ALAC informa profundidad de bits; AAC no.
            if bit_depth.is_some() { ("ALAC", true) } else { ("AAC", false) }
        }
        FileType::Aac => ("AAC", false),
        FileType::Ape => ("APE", true),
        FileType::WavPack => ("WAVPACK", true),
        _ => match ext.as_str() {
            "flac" => ("FLAC", true),
            "wav" | "wave" => ("WAV", true),
            "aif" | "aiff" | "aifc" => ("AIFF", true),
            _ => ("AUDIO", false),
        },
    };

    let folder = path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let file_stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let folder_name = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();

    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let get = |f: fn(&Tag) -> Option<std::borrow::Cow<'_, str>>| -> Option<String> {
        tag.and_then(|t| f(t).map(|s| s.trim().to_string())).filter(|s| !s.is_empty())
    };
    let title = get(|t| t.title()).unwrap_or_else(|| file_stem.clone());
    let artist = get(|t| t.artist()).unwrap_or_else(|| "Artista desconocido".into());
    let album = get(|t| t.album()).unwrap_or_else(|| folder_name.clone());
    let album_artist = tag
        .and_then(|t| t.get_string(&ItemKey::AlbumArtist).map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| artist.clone());
    let genre = get(|t| t.genre());
    let year = tag.and_then(|t| t.year()).filter(|y| *y > 0).or_else(|| {
        tag.and_then(|t| t.get_string(&ItemKey::RecordingDate))
            .and_then(|d| d.get(0..4))
            .and_then(|y| y.parse().ok())
    });

    let id = stable_hash(&path.to_string_lossy());
    let cover = tag
        .and_then(|t| {
            t.pictures()
                .iter()
                .find(|p| p.pic_type() == PictureType::CoverFront)
                .or_else(|| t.pictures().first())
        })
        .and_then(|pic| {
            let key = stable_hash(&format!("{folder}|{album}"));
            save_cover(pic.data(), &key, cover_dir).then_some(key)
        })
        .or_else(|| folder_cover(path.parent()?, cover_dir));

    Some(Track {
        id,
        path: path.to_string_lossy().to_string(),
        folder,
        title,
        artist,
        album_artist,
        album,
        year,
        track_number: tag.and_then(|t| t.track()),
        disc_number: tag.and_then(|t| t.disk()),
        genre,
        duration: props.duration().as_secs_f64(),
        // Opus siempre se decodifica a 48 kHz (la cabecera guarda la frecuencia original).
        sample_rate: if codec == "OPUS" { 48_000 } else { props.sample_rate().unwrap_or(44_100) },
        bit_depth: if lossless { bit_depth.or(Some(16)) } else { None },
        channels: props.channels().map(|c| c as u32).unwrap_or(2),
        bitrate: props.audio_bitrate(),
        codec: codec.to_string(),
        lossless,
        rg_track_gain: tag.and_then(|t| tag_f32(t, &ItemKey::ReplayGainTrackGain)),
        rg_track_peak: tag.and_then(|t| tag_f32(t, &ItemKey::ReplayGainTrackPeak)),
        rg_album_gain: tag.and_then(|t| tag_f32(t, &ItemKey::ReplayGainAlbumGain)),
        rg_album_peak: tag.and_then(|t| tag_f32(t, &ItemKey::ReplayGainAlbumPeak)),
        cover,
        mtime,
        start: None,
        end: None,
    })
}

const COVER_NAMES: &[&str] = &["cover", "folder", "front", "albumart", "album", "albumartsmall"];

pub(crate) fn folder_cover(dir: &Path, cover_dir: &Path) -> Option<String> {
    let key = stable_hash(&format!("dir|{}", dir.to_string_lossy()));
    if cover_dir.join(format!("{key}.jpg")).exists() {
        return Some(key);
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut best: Option<(usize, PathBuf)> = None;
    for e in entries.flatten() {
        let p = e.path();
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "jpg" | "jpeg" | "png") {
            continue;
        }
        let stem = p.file_stem().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
        let rank = COVER_NAMES.iter().position(|n| *n == stem).unwrap_or(COVER_NAMES.len());
        if best.as_ref().map(|(r, _)| rank < *r).unwrap_or(true) {
            best = Some((rank, p));
        }
    }
    let (_, file) = best?;
    let bytes = fs::read(file).ok()?;
    save_cover(&bytes, &key, cover_dir).then_some(key)
}

/// Guarda una versión de 800 px en JPEG (una sola vez por clave).
pub(crate) fn save_cover(bytes: &[u8], key: &str, cover_dir: &Path) -> bool {
    let out = cover_dir.join(format!("{key}.jpg"));
    if out.exists() {
        return true;
    }
    let Ok(img) = image::load_from_memory(bytes) else { return false };
    let img = if img.width() > 800 || img.height() > 800 { img.thumbnail(800, 800) } else { img };
    // Varias pistas del mismo álbum se leen en paralelo: escribir a un
    // temporal único y renombrar evita archivos a medio escribir.
    let tmp = cover_dir.join(format!("{key}.{}.tmp", rand::random::<u32>()));
    let ok = img.to_rgb8().save_with_format(&tmp, image::ImageFormat::Jpeg).is_ok()
        && fs::rename(&tmp, &out).is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
    }
    ok || out.exists()
}

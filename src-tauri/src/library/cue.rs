//! Hojas CUE: un archivo de audio (o varios) dividido en pistas.

use std::path::{Path, PathBuf};

use super::{read_track, stable_hash, Track};

#[derive(Debug, Default, Clone)]
pub struct CueTrack {
    pub number: u32,
    pub title: Option<String>,
    pub performer: Option<String>,
    /// INDEX 01 en segundos.
    pub start: f64,
    pub rg_gain: Option<f32>,
    pub rg_peak: Option<f32>,
}

#[derive(Debug, Default, Clone)]
pub struct CueFile {
    pub path: PathBuf,
    pub tracks: Vec<CueTrack>,
}

#[derive(Debug, Default, Clone)]
pub struct Sheet {
    pub cue_path: PathBuf,
    pub title: Option<String>,
    pub performer: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub disc: Option<u32>,
    pub rg_album_gain: Option<f32>,
    pub rg_album_peak: Option<f32>,
    pub files: Vec<CueFile>,
}

fn decode_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        // Muchas hojas antiguas vienen en Latin-1 / Windows-1252.
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    }
}

/// Separa una línea en palabras, respetando comillas.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// "mm:ss:ff" (75 fotogramas por segundo) → segundos.
fn msf(s: &str) -> Option<f64> {
    let p: Vec<&str> = s.split(':').collect();
    if p.len() != 3 {
        return None;
    }
    let m: f64 = p[0].parse().ok()?;
    let sec: f64 = p[1].parse().ok()?;
    let f: f64 = p[2].parse().ok()?;
    Some(m * 60.0 + sec + f / 75.0)
}

fn parse_db(s: &str) -> Option<f32> {
    s.trim().trim_end_matches("dB").trim_end_matches("db").trim().replace(',', ".").parse().ok()
}

/// Busca el archivo de audio referido; si no existe con ese nombre exacto,
/// prueba sin distinguir mayúsculas y con otras extensiones (hojas hechas
/// para un .wav que luego se comprimió a FLAC, etc.).
fn resolve(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let direct = dir.join(&name);
    // Con subcarpetas se usa tal cual; si no, se busca en la carpeta para
    // obtener el nombre real (mayúsculas incluidas) y no duplicar el archivo.
    if name.contains('/') && direct.is_file() {
        return Some(direct);
    }
    let file_name = Path::new(&name).file_name()?.to_string_lossy().to_lowercase();
    let stem = Path::new(&file_name).file_stem()?.to_string_lossy().to_string();
    let mut alt: Option<PathBuf> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        let n = p.file_name()?.to_string_lossy().to_lowercase();
        if n == file_name {
            return Some(p);
        }
        let s = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        if s == stem && super::is_audio(&p) {
            alt = Some(p);
        }
    }
    alt.or_else(|| direct.is_file().then_some(direct))
}

pub fn parse(text: &str, cue_path: &Path) -> Sheet {
    let dir = cue_path.parent().unwrap_or(Path::new("."));
    let mut sheet = Sheet { cue_path: cue_path.to_path_buf(), ..Default::default() };
    let mut file: Option<CueFile> = None;
    let mut track: Option<CueTrack> = None;
    let mut skip_file = false;

    let flush_track = |file: &mut Option<CueFile>, track: &mut Option<CueTrack>, skip: bool| {
        if let (Some(f), Some(t)) = (file.as_mut(), track.take()) {
            if !skip && t.start >= 0.0 {
                f.tracks.push(t);
            }
        }
    };

    for line in text.lines() {
        let w = words(line.trim());
        if w.is_empty() {
            continue;
        }
        let key = w[0].to_ascii_uppercase();
        let arg = w.get(1).cloned().unwrap_or_default();
        match key.as_str() {
            "FILE" => {
                flush_track(&mut file, &mut track, skip_file);
                if let Some(f) = file.take() {
                    sheet.files.push(f);
                }
                match resolve(dir, &arg).filter(|p| super::is_audio(p)) {
                    Some(p) => {
                        skip_file = false;
                        file = Some(CueFile { path: p, tracks: vec![] });
                    }
                    None => {
                        skip_file = true;
                        file = None;
                    }
                }
            }
            "TRACK" => {
                flush_track(&mut file, &mut track, skip_file);
                let is_audio = w.get(2).map(|t| t.eq_ignore_ascii_case("AUDIO")).unwrap_or(true);
                if is_audio {
                    track = Some(CueTrack { number: arg.parse().unwrap_or(0), start: -1.0, ..Default::default() });
                }
            }
            "INDEX" => {
                if let Some(t) = track.as_mut() {
                    let n: u32 = arg.parse().unwrap_or(99);
                    if let Some(sec) = w.get(2).and_then(|s| msf(s)) {
                        // INDEX 01 es el inicio; INDEX 00 (pregap) solo si no hay 01.
                        if n == 1 || (n == 0 && t.start < 0.0) {
                            t.start = sec;
                        }
                    }
                }
            }
            "TITLE" => match track.as_mut() {
                Some(t) => t.title = Some(arg),
                None => sheet.title = Some(arg),
            },
            "PERFORMER" => match track.as_mut() {
                Some(t) => t.performer = Some(arg),
                None => sheet.performer = Some(arg),
            },
            "REM" => {
                let sub = arg.to_ascii_uppercase();
                let val = w.get(2..).map(|v| v.join(" ")).unwrap_or_default();
                match (sub.as_str(), track.as_mut()) {
                    ("GENRE", None) => sheet.genre = Some(val),
                    ("DATE", None) => sheet.year = val.get(0..4).and_then(|y| y.parse().ok()),
                    ("DISCNUMBER", None) => sheet.disc = val.parse().ok(),
                    ("REPLAYGAIN_ALBUM_GAIN", _) => sheet.rg_album_gain = parse_db(&val),
                    ("REPLAYGAIN_ALBUM_PEAK", _) => sheet.rg_album_peak = parse_db(&val),
                    ("REPLAYGAIN_TRACK_GAIN", Some(t)) => t.rg_gain = parse_db(&val),
                    ("REPLAYGAIN_TRACK_PEAK", Some(t)) => t.rg_peak = parse_db(&val),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    flush_track(&mut file, &mut track, skip_file);
    if let Some(f) = file.take() {
        sheet.files.push(f);
    }
    sheet.files.retain(|f| !f.tracks.is_empty());
    sheet
}

pub fn parse_file(path: &Path) -> Option<Sheet> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 1 << 20 {
        return None;
    }
    let sheet = parse(&decode_text(&bytes), path);
    (!sheet.files.is_empty()).then_some(sheet)
}

/// Convierte la hoja en pistas de la biblioteca.
pub fn tracks(sheet: &Sheet, cover_dir: &Path) -> Vec<Track> {
    let mut out = Vec::new();
    let cue_mtime = super::mtime_of(&sheet.cue_path);
    for f in &sheet.files {
        let mtime = super::mtime_of(&f.path).max(cue_mtime);
        let Some(base) = read_track(&f.path, mtime, cover_dir) else { continue };
        let total = base.duration;
        for (i, t) in f.tracks.iter().enumerate() {
            let end = f.tracks.get(i + 1).map(|n| n.start).filter(|e| *e > t.start);
            let duration = end.unwrap_or(total) - t.start;
            if duration <= 0.0 {
                continue;
            }
            let mut tr = base.clone();
            tr.id = stable_hash(&format!("{}#{}", f.path.to_string_lossy(), t.number));
            tr.title = t.title.clone().unwrap_or_else(|| format!("Pista {}", t.number));
            let album_artist = sheet.performer.clone().unwrap_or_else(|| base.album_artist.clone());
            tr.artist = t.performer.clone().unwrap_or_else(|| album_artist.clone());
            tr.album_artist = album_artist;
            if let Some(a) = &sheet.title {
                tr.album = a.clone();
            }
            tr.track_number = Some(t.number);
            if sheet.disc.is_some() {
                tr.disc_number = sheet.disc;
            }
            if sheet.genre.is_some() {
                tr.genre = sheet.genre.clone();
            }
            if sheet.year.is_some() {
                tr.year = sheet.year;
            }
            tr.rg_track_gain = t.rg_gain;
            tr.rg_track_peak = t.rg_peak;
            if sheet.rg_album_gain.is_some() {
                tr.rg_album_gain = sheet.rg_album_gain;
                tr.rg_album_peak = sheet.rg_album_peak;
            }
            tr.duration = duration;
            tr.start = Some(t.start);
            tr.end = end;
            out.push(tr);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hoja_basica() {
        let text = r#"REM GENRE Jazz
REM DATE 1959
PERFORMER "Miles Davis"
TITLE "Kind of Blue"
FILE "noexiste.flac" WAVE
  TRACK 01 AUDIO
    TITLE "So What"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Freddie Freeloader"
    INDEX 00 09:20:00
    INDEX 01 09:22:30
"#;
        let s = parse(text, Path::new("/tmp/x.cue"));
        assert_eq!(s.title.as_deref(), Some("Kind of Blue"));
        assert_eq!(s.year, Some(1959));
        assert!(s.files.is_empty()); // el archivo no existe
        assert!((msf("09:22:30").unwrap() - 562.4).abs() < 1e-9);
        assert_eq!(words(r#"FILE "My Song.flac" WAVE"#), vec!["FILE", "My Song.flac", "WAVE"]);
    }
}

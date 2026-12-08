//! Metadatos de DSF/DFF: propiedades del flujo DSD y etiqueta ID3v2 (lector mínimo propio,
//! lofty no lee estos contenedores).

use std::collections::HashMap;
use std::path::Path;

use super::{folder_cover, save_cover, stable_hash, Track};
use crate::audio::dsd;

#[derive(Default)]
struct Id3 {
    text: HashMap<String, String>,
    txxx: HashMap<String, String>,
    picture: Option<Vec<u8>>,
}

fn decode(enc: u8, b: &[u8]) -> String {
    let s = match enc {
        1 | 2 => {
            let (le, body) = match b {
                [0xFF, 0xFE, rest @ ..] => (true, rest),
                [0xFE, 0xFF, rest @ ..] => (false, rest),
                _ => (enc == 1, b),
            };
            let u: Vec<u16> = body
                .chunks_exact(2)
                .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
                .collect();
            String::from_utf16_lossy(&u)
        }
        3 => String::from_utf8_lossy(b).into_owned(),
        _ => b.iter().map(|c| *c as char).collect(),
    };
    s.trim_matches(char::from(0)).trim().to_string()
}

/// Posición del terminador de cadena según la codificación.
fn term(enc: u8, b: &[u8]) -> (usize, usize) {
    if enc == 1 || enc == 2 {
        let mut i = 0;
        while i + 1 < b.len() {
            if b[i] == 0 && b[i + 1] == 0 {
                return (i, i + 2);
            }
            i += 2;
        }
        (b.len(), b.len())
    } else {
        match b.iter().position(|c| *c == 0) {
            Some(i) => (i, i + 1),
            None => (b.len(), b.len()),
        }
    }
}

fn synchsafe(b: &[u8]) -> usize {
    b.iter().fold(0usize, |a, x| (a << 7) | (*x as usize & 0x7F))
}

fn parse_id3(tag: &[u8]) -> Id3 {
    let mut out = Id3::default();
    if tag.len() < 10 || &tag[0..3] != b"ID3" {
        return out;
    }
    let ver = tag[3];
    if ver < 3 {
        return out;
    }
    let size = synchsafe(&tag[6..10]).min(tag.len() - 10);
    let body = &tag[10..10 + size];
    let mut p = 0;
    if tag[5] & 0x40 != 0 && body.len() >= 4 {
        // Cabecera extendida.
        let ext = if ver == 4 { synchsafe(&body[0..4]) } else { u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize + 4 };
        p = ext;
    }
    while p + 10 <= body.len() {
        let id = &body[p..p + 4];
        if id[0] == 0 {
            break;
        }
        let fsize = if ver == 4 { synchsafe(&body[p + 4..p + 8]) } else { u32::from_be_bytes([body[p + 4], body[p + 5], body[p + 6], body[p + 7]]) as usize };
        let start = p + 10;
        let end = (start + fsize).min(body.len());
        let data = &body[start..end];
        let id = String::from_utf8_lossy(id).to_string();
        if !data.is_empty() {
            let enc = data[0];
            match id.as_str() {
                "APIC" => {
                    let rest = &data[1..];
                    let mime_end = rest.iter().position(|c| *c == 0).unwrap_or(rest.len());
                    let after_mime = (mime_end + 1).min(rest.len());
                    let pic_type = rest.get(after_mime).copied().unwrap_or(0);
                    let desc = &rest[(after_mime + 1).min(rest.len())..];
                    let (_, skip) = term(enc, desc);
                    let img = &desc[skip.min(desc.len())..];
                    if out.picture.is_none() || pic_type == 3 {
                        out.picture = Some(img.to_vec());
                    }
                }
                "TXXX" => {
                    let rest = &data[1..];
                    let (d_end, v_start) = term(enc, rest);
                    let k = decode(enc, &rest[..d_end]).to_ascii_uppercase();
                    let v = decode(enc, &rest[v_start.min(rest.len())..]);
                    out.txxx.insert(k, v);
                }
                _ if id.starts_with('T') => {
                    out.text.insert(id, decode(enc, &data[1..]));
                }
                _ => {}
            }
        }
        p = start + fsize;
    }
    out
}

fn num(s: Option<&String>) -> Option<u32> {
    s.and_then(|v| v.split('/').next()).and_then(|v| v.trim().parse().ok())
}

fn db(s: Option<&String>) -> Option<f32> {
    s.and_then(|v| v.trim().trim_end_matches("dB").trim_end_matches("db").trim().replace(',', ".").parse().ok())
}

pub fn read_dsd_track(path: &Path, mtime: u64, cover_dir: &Path) -> Option<Track> {
    let info = dsd::probe(path).ok()?;
    let id3 = info.id3.as_deref().map(parse_id3).unwrap_or_default();
    let t = |k: &str| id3.text.get(k).filter(|s| !s.is_empty()).cloned();

    let folder = path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let file_stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let folder_name = path.parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default();

    let title = t("TIT2").or(info.diin_title.clone()).unwrap_or(file_stem);
    let artist = t("TPE1").or(info.diin_artist.clone()).unwrap_or_else(|| "Artista desconocido".into());
    let album = t("TALB").unwrap_or(folder_name);
    let album_artist = t("TPE2").unwrap_or_else(|| artist.clone());
    let year = t("TDRC").or(t("TYER")).and_then(|y| y.get(0..4).and_then(|y| y.parse().ok()));
    let cover = id3
        .picture
        .as_deref()
        .and_then(|pic| {
            let key = stable_hash(&format!("{folder}|{album}"));
            save_cover(pic, &key, cover_dir).then_some(key)
        })
        .or_else(|| folder_cover(path.parent()?, cover_dir));
    let duration = info.samples as f64 / info.dsd_rate.max(1) as f64;
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    Some(Track {
        id: stable_hash(&path.to_string_lossy()),
        path: path.to_string_lossy().to_string(),
        folder,
        title,
        artist,
        album_artist,
        album,
        year,
        track_number: num(id3.text.get("TRCK")),
        disc_number: num(id3.text.get("TPOS")),
        genre: t("TCON"),
        duration,
        sample_rate: info.dsd_rate,
        bit_depth: Some(1),
        channels: info.channels as u32,
        bitrate: (duration > 0.0).then(|| (size as f64 * 8.0 / duration / 1000.0) as u32),
        codec: "DSD".into(),
        lossless: true,
        rg_track_gain: db(id3.txxx.get("REPLAYGAIN_TRACK_GAIN")),
        rg_track_peak: db(id3.txxx.get("REPLAYGAIN_TRACK_PEAK")),
        rg_album_gain: db(id3.txxx.get("REPLAYGAIN_ALBUM_GAIN")),
        rg_album_peak: db(id3.txxx.get("REPLAYGAIN_ALBUM_PEAK")),
        cover,
        mtime,
        start: None,
        end: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id3_texto() {
        // ID3v2.3 con TIT2 = "Hola" (Latin-1).
        let mut frame = b"TIT2".to_vec();
        frame.extend_from_slice(&5u32.to_be_bytes());
        frame.extend_from_slice(&[0, 0, 0]);
        frame.extend_from_slice(b"Hola");
        let mut tag = b"ID3\x03\x00\x00".to_vec();
        let n = frame.len();
        tag.extend_from_slice(&[0, 0, (n >> 7) as u8 & 0x7F, n as u8 & 0x7F]);
        tag.extend(frame);
        let id = parse_id3(&tag);
        assert_eq!(id.text.get("TIT2").map(|s| s.as_str()), Some("Hola"));
    }
}

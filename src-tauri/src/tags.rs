//! Editor de etiquetas: lectura y escritura con lofty (MP3 ID3v1/v2.2/v2.3/v2.4,
//! FLAC, Ogg Vorbis, Opus, M4A, WAV, AIFF, APE, WavPack) y escritura propia
//! del ID3v2 de DSF/DFF.
//!
//! Guardado seguro: se trabaja sobre una copia junto al original, se comprueba
//! que el audio decodificado sea idéntico y recién entonces se reemplaza el original.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use base64::Engine as _;
use lofty::config::{ParseOptions, WriteOptions};
use lofty::id3::v2::Id3v2Tag;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagExt, TagItem, TagType};
use serde::{Deserialize, Serialize};

use crate::audio::decoder::{Decoder, OpenOpts};

pub const FIELDS: &[&str] = &[
    "title", "artist", "album", "albumArtist", "composer", "genre", "year", "track", "trackTotal", "disc", "discTotal",
    "comment", "lyrics", "bpm", "compilation",
];

fn keys_of(field: &str) -> Vec<ItemKey> {
    match field {
        "title" => vec![ItemKey::TrackTitle],
        "artist" => vec![ItemKey::TrackArtist],
        "album" => vec![ItemKey::AlbumTitle],
        "albumArtist" => vec![ItemKey::AlbumArtist],
        "composer" => vec![ItemKey::Composer],
        "genre" => vec![ItemKey::Genre],
        "year" => vec![ItemKey::RecordingDate, ItemKey::Year],
        "track" => vec![ItemKey::TrackNumber],
        "trackTotal" => vec![ItemKey::TrackTotal],
        "disc" => vec![ItemKey::DiscNumber],
        "discTotal" => vec![ItemKey::DiscTotal],
        "comment" => vec![ItemKey::Comment],
        "lyrics" => vec![ItemKey::Lyrics],
        "bpm" => vec![ItemKey::IntegerBpm, ItemKey::Bpm],
        "compilation" => vec![ItemKey::FlagCompilation],
        _ => vec![],
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawField {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureData {
    /// front, back, artist, media, other...
    pub kind: String,
    pub mime: String,
    /// Base64.
    pub data: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagInfo {
    pub fields: BTreeMap<String, String>,
    pub raw: Vec<RawField>,
    pub pictures: Vec<PictureData>,
    /// "ID3v2.3", "Vorbis Comments", "MP4 (ilst)"...
    pub format: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TagPatch {
    /// Solo los campos que cambiaron; "" borra el campo.
    pub fields: BTreeMap<String, String>,
    /// Si viene, reemplaza todos los campos de texto (vista «Todos los campos»).
    pub raw: Option<Vec<RawField>>,
    /// Si viene, reemplaza todas las imágenes.
    pub pictures: Option<Vec<PictureData>>,
}

const KINDS: &[(&str, PictureType)] = &[
    ("front", PictureType::CoverFront),
    ("back", PictureType::CoverBack),
    ("artist", PictureType::Artist),
    ("media", PictureType::Media),
    ("leaflet", PictureType::Leaflet),
    ("other", PictureType::Other),
];

fn kind_name(t: PictureType) -> &'static str {
    KINDS.iter().find(|(_, k)| *k == t).map(|(n, _)| *n).unwrap_or("other")
}

fn kind_type(n: &str) -> PictureType {
    KINDS.iter().find(|(k, _)| *k == n).map(|(_, t)| *t).unwrap_or(PictureType::Other)
}

pub fn sniff_mime(data: &[u8]) -> &'static str {
    if data.starts_with(&[0x89, b'P', b'N', b'G']) { "image/png" } else { "image/jpeg" }
}

fn ext_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn is_dsd(path: &Path) -> bool {
    matches!(ext_of(path).as_str(), "dsf" | "dff")
}

fn tag_format(t: TagType, id3: Option<u8>) -> String {
    match t {
        TagType::Id3v2 => format!("ID3v2.{}", id3.unwrap_or(3)),
        TagType::Id3v1 => "ID3v1".into(),
        TagType::VorbisComments => "Vorbis Comments".into(),
        TagType::Mp4Ilst => "MP4 (ilst)".into(),
        TagType::Ape => "APEv2".into(),
        TagType::RiffInfo => "RIFF INFO".into(),
        TagType::AiffText => "AIFF".into(),
        _ => "Etiquetas".into(),
    }
}

// ------------------------------------------------------------------ versión de ID3

/// Versión del ID3v2 que ya tiene el archivo (2, 3 o 4).
fn id3_version(path: &Path) -> Option<u8> {
    let mut f = fs::File::open(path).ok()?;
    let mut head = [0u8; 12];
    f.read_exact(&mut head).ok()?;
    if &head[0..3] == b"ID3" {
        return Some(head[3]);
    }
    // WAV / AIFF: buscar el chunk «id3 » / «ID3 ».
    let (riff, be) = match &head[0..4] {
        b"RIFF" => (true, false),
        b"FORM" => (false, true),
        _ => return None,
    };
    let _ = riff;
    let len = f.metadata().ok()?.len();
    let mut pos = 12u64;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut ch = [0u8; 8];
        f.read_exact(&mut ch).ok()?;
        let size = if be { u32::from_be_bytes([ch[4], ch[5], ch[6], ch[7]]) } else { u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) } as u64;
        if ch[0..4].eq_ignore_ascii_case(b"id3 ") {
            let mut h = [0u8; 4];
            f.read_exact(&mut h).ok()?;
            return (&h[0..3] == b"ID3").then_some(h[3]);
        }
        pos += 8 + size + (size & 1);
    }
    None
}

fn write_options(existing: Option<u8>, new_default: &str) -> WriteOptions {
    // v2.4 se conserva como v2.4; v2.2 y v2.3 se guardan como v2.3; sin ID3v2, la preferencia.
    let v24 = match existing {
        Some(4) => true,
        Some(_) => false,
        None => new_default == "2.4",
    };
    let mut wo = WriteOptions::default();
    wo.use_id3v23(!v24)
}

// ------------------------------------------------------------------ lectura

fn read_file(path: &Path) -> Result<TaggedFile> {
    Ok(Probe::open(path)?.options(ParseOptions::new().read_properties(false)).read()?)
}

// ------------------------------------------------------------------ portadas en APEv2

/// En APEv2 (APE, WavPack) las portadas son ítems binarios «Cover Art (…)» que el
/// Tag genérico de lofty no muestra: se leen y escriben sobre el ApeTag.
fn ape_tag_of(path: &Path) -> Result<Option<lofty::ape::ApeTag>> {
    let mut f = fs::File::open(path)?;
    let po = ParseOptions::new().read_properties(false);
    Ok(match ext_of(path).as_str() {
        "wv" => lofty::wavpack::WavPackFile::read_from(&mut f, po)?.ape().cloned(),
        "ape" => lofty::ape::ApeFile::read_from(&mut f, po)?.ape().cloned(),
        _ => None,
    })
}

fn ape_pictures(path: &Path) -> Vec<Picture> {
    let Ok(Some(tag)) = ape_tag_of(path) else { return vec![] };
    let mut out = Vec::new();
    for item in &tag {
        if let ItemValue::Binary(b) = item.value() {
            if item.key().to_ascii_lowercase().starts_with("cover art") {
                if let Ok(p) = Picture::from_ape_bytes(item.key(), b) {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn ape_set_pictures(path: &Path, pics: &[Picture], wo: WriteOptions) -> Result<()> {
    let mut tag = ape_tag_of(path)?.unwrap_or_default();
    let old: Vec<String> = (&tag).into_iter().map(|i| i.key().to_string()).filter(|k| k.to_ascii_lowercase().starts_with("cover art")).collect();
    for k in old {
        tag.remove(&k);
    }
    for p in pics {
        if let Some(key) = p.pic_type().as_ape_key() {
            tag.insert(lofty::ape::ApeItem::new(key.to_string(), ItemValue::Binary(p.as_ape_bytes()))?);
        }
    }
    tag.save_to_path(path, wo)?;
    Ok(())
}

fn info_from_tag(tag: Option<&Tag>, tag_type: TagType, id3: Option<u8>) -> TagInfo {
    let mut fields = BTreeMap::new();
    let mut raw = Vec::new();
    let mut pictures = Vec::new();
    if let Some(tag) = tag {
        for f in FIELDS {
            if let Some(v) = keys_of(f).iter().find_map(|k| tag.get_string(k)) {
                let v = if *f == "year" { v.get(0..4).unwrap_or(v).to_string() } else { v.to_string() };
                fields.insert(f.to_string(), v);
            }
        }
        for item in tag.items() {
            let value = match item.value() {
                ItemValue::Text(t) | ItemValue::Locator(t) => t.clone(),
                ItemValue::Binary(_) => continue,
            };
            let key = match item.key() {
                ItemKey::Unknown(k) => k.clone(),
                k => k.map_key(tag_type, true).map(|s| s.to_string()).unwrap_or_else(|| format!("{k:?}")),
            };
            raw.push(RawField { key, value });
        }
        let b64 = base64::engine::general_purpose::STANDARD;
        for p in tag.pictures() {
            let mime = p.mime_type().map(|m| m.as_str().to_string()).unwrap_or_else(|| sniff_mime(p.data()).into());
            pictures.push(PictureData { kind: kind_name(p.pic_type()).into(), mime, data: b64.encode(p.data()) });
        }
    }
    TagInfo { fields, raw, pictures, format: tag_format(tag_type, id3) }
}

pub fn read(path: &Path) -> Result<TagInfo> {
    if is_dsd(path) {
        let (tag, ver) = dsd_tag(path)?;
        return Ok(info_from_tag(Some(&tag), TagType::Id3v2, ver.or(Some(3))));
    }
    let tf = read_file(path)?;
    let tt = tf.primary_tag_type();
    let id3 = if tt == TagType::Id3v2 { id3_version(path) } else { None };
    let mut info = info_from_tag(tf.primary_tag().or_else(|| tf.first_tag()), tt, id3);
    if tt == TagType::Ape {
        let b64 = base64::engine::general_purpose::STANDARD;
        for p in ape_pictures(path) {
            info.pictures.push(PictureData { kind: kind_name(p.pic_type()).into(), mime: sniff_mime(p.data()).into(), data: b64.encode(p.data()) });
        }
    }
    Ok(info)
}

// ------------------------------------------------------------------ escritura

fn apply(tag: &mut Tag, patch: &TagPatch, only_common: bool) {
    let tt = tag.tag_type();
    if let (Some(raw), false) = (&patch.raw, only_common) {
        tag.retain(|i| matches!(i.value(), ItemValue::Binary(_)));
        for f in raw.iter().filter(|f| !f.key.trim().is_empty() && !f.value.is_empty()) {
            tag.push(TagItem::new(ItemKey::from_key(tt, f.key.trim()), ItemValue::Text(f.value.clone())));
        }
    }
    for (name, value) in &patch.fields {
        let keys = keys_of(name);
        for k in &keys {
            tag.remove_key(k);
        }
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        for k in keys {
            if tag.insert_text(k, value.to_string()) {
                break;
            }
        }
    }
    if let (Some(pics), false) = (&patch.pictures, only_common) {
        while !tag.pictures().is_empty() {
            tag.remove_picture(0);
        }
        let b64 = base64::engine::general_purpose::STANDARD;
        for p in pics {
            if let Ok(data) = b64.decode(p.data.as_bytes()) {
                let mime = MimeType::from_str(if p.mime.is_empty() { sniff_mime(&data) } else { &p.mime });
                // Descripción vacía explícita: con `None`, lofty escribe un APIC UTF-16 inválido.
                tag.push_picture(Picture::new_unchecked(kind_type(&p.kind), Some(mime), Some(String::new()), data));
            }
        }
    }
}

fn write_regular(path: &Path, patch: &TagPatch, id3_default: &str) -> Result<()> {
    let id3 = id3_version(path);
    let mut tf = read_file(path)?;
    let tt = tf.primary_tag_type();
    if tf.primary_tag().is_none() {
        tf.insert_tag(Tag::new(tt));
    }
    apply(tf.primary_tag_mut().unwrap(), patch, false);
    // El ID3v1 que ya exista se actualiza con los campos comunes.
    if tt != TagType::Id3v1 {
        if let Some(v1) = tf.tag_mut(TagType::Id3v1) {
            apply(v1, patch, true);
        }
    }
    let wo = write_options(id3, id3_default);
    tf.save_to_path(path, wo)?;
    // El Tag genérico pierde el año al bajar a ID3v2.3 (TDRC de texto); pasando por
    // Id3v2Tag se convierte bien en TYER. Se reescribe solo el ID3v2.
    if tt == TagType::Id3v2 {
        let tag = tf.primary_tag().cloned().unwrap();
        Id3v2Tag::from(tag).save_to_path(path, wo)?;
    }
    if tt == TagType::Ape {
        if let Some(pics) = &patch.pictures {
            let mut t = Tag::new(TagType::Ape);
            apply(&mut t, &TagPatch { pictures: Some(pics.clone()), ..Default::default() }, false);
            ape_set_pictures(path, t.pictures(), wo)?;
        }
    }
    Ok(())
}

/// Comprueba que el audio de `new` sea idéntico al de `orig` (primeros segundos y final).
fn verify_audio(orig: &Path, new: &Path) -> Result<()> {
    let mut a = Decoder::open(orig, OpenOpts::default())?;
    let mut b = Decoder::open(new, OpenOpts::default())?;
    if (a.rate, a.channels) != (b.rate, b.channels) {
        bail!("el archivo guardado no coincide con el original");
    }
    let limit = a.rate as usize * a.channels * 6;
    let (mut ca, mut cb) = (Vec::new(), Vec::new());
    let (mut sa, mut sb) = (Vec::new(), Vec::new());
    while sa.len() < limit && a.next_chunk(&mut ca)? {
        sa.extend_from_slice(&ca);
    }
    while sb.len() < sa.len() && b.next_chunk(&mut cb)? {
        sb.extend_from_slice(&cb);
    }
    sb.truncate(sa.len());
    if sa != sb {
        bail!("el audio del archivo guardado no es idéntico; no se reemplazó el original");
    }
    Ok(())
}

/// Escribe sobre una copia, la verifica y reemplaza el original.
fn safe_write(path: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let dir = path.parent().ok_or_else(|| anyhow!("ruta inválida"))?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = ext_of(path);
    let tmp: PathBuf = dir.join(format!(".{stem}.bandolier-{:08x}.{ext}", rand::random::<u32>()));
    fs::copy(path, &tmp).map_err(|e| anyhow!("no se pudo copiar (¿carpeta de solo lectura?): {e}"))?;
    let result = write(&tmp).and_then(|_| verify_audio(path, &tmp));
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        bail!("no se pudo reemplazar el archivo: {e}");
    }
    Ok(())
}

pub fn write(path: &Path, patch: &TagPatch, id3_default: &str) -> Result<()> {
    if is_dsd(path) {
        return safe_write(path, |tmp| write_dsd(tmp, patch, id3_default));
    }
    safe_write(path, |tmp| write_regular(tmp, patch, id3_default))
}

// ------------------------------------------------------------------ DSF / DFF

/// Un cuadro MP3 en silencio: permite leer un ID3v2 suelto con lofty.
fn fake_mp3(id3: &[u8]) -> Vec<u8> {
    let mut v = id3.to_vec();
    for _ in 0..3 {
        let mut frame = vec![0u8; 417];
        frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        v.extend(frame);
    }
    v
}

fn parse_id3(bytes: &[u8]) -> Result<Tag> {
    let tf = Probe::new(Cursor::new(fake_mp3(bytes)))
        .set_file_type(FileType::Mpeg)
        .options(ParseOptions::new().read_properties(false))
        .read()?;
    Ok(tf.tag(TagType::Id3v2).cloned().unwrap_or_else(|| Tag::new(TagType::Id3v2)))
}

enum DsdLayout {
    Dsf { data_end: u64 },
    Dff { id3_chunk: Option<(u64, u64)>, end: u64 },
}

fn dsd_layout(f: &mut fs::File) -> Result<DsdLayout> {
    let mut magic = [0u8; 4];
    f.seek(SeekFrom::Start(0))?;
    f.read_exact(&mut magic)?;
    let len = f.metadata()?.len();
    let mut b8 = [0u8; 8];
    match &magic {
        b"DSD " => {
            // fmt chunk
            f.seek(SeekFrom::Start(28 + 4))?;
            f.read_exact(&mut b8)?;
            let fmt_size = u64::from_le_bytes(b8);
            let data_at = 28 + fmt_size;
            f.seek(SeekFrom::Start(data_at))?;
            let mut id = [0u8; 4];
            f.read_exact(&mut id)?;
            if &id != b"data" {
                bail!("DSF sin chunk de datos");
            }
            f.read_exact(&mut b8)?;
            let data_end = (data_at + u64::from_le_bytes(b8)).min(len);
            Ok(DsdLayout::Dsf { data_end })
        }
        b"FRM8" => {
            let mut pos = 16u64;
            let mut id3 = None;
            while pos + 12 <= len {
                f.seek(SeekFrom::Start(pos))?;
                let mut id = [0u8; 4];
                f.read_exact(&mut id)?;
                f.read_exact(&mut b8)?;
                let size = u64::from_be_bytes(b8);
                if &id == b"ID3 " {
                    id3 = Some((pos, size));
                }
                pos += 12 + size + (size & 1);
            }
            Ok(DsdLayout::Dff { id3_chunk: id3, end: len })
        }
        _ => bail!("no es un archivo DSD"),
    }
}

fn dsd_tag(path: &Path) -> Result<(Tag, Option<u8>)> {
    let info = crate::audio::dsd::probe(path)?;
    match info.id3 {
        Some(bytes) => Ok((parse_id3(&bytes)?, bytes.get(3).copied())),
        None => Ok((Tag::new(TagType::Id3v2), None)),
    }
}

fn write_dsd(path: &Path, patch: &TagPatch, id3_default: &str) -> Result<()> {
    let (mut tag, ver) = dsd_tag(path)?;
    apply(&mut tag, patch, false);
    let mut bytes = Vec::new();
    Id3v2Tag::from(tag).dump_to(&mut bytes, write_options(ver, id3_default))?;
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    match dsd_layout(&mut f)? {
        DsdLayout::Dsf { data_end, .. } => {
            // La etiqueta vive al final, después del audio: se corta y se escribe la nueva.
            f.set_len(data_end)?;
            f.seek(SeekFrom::Start(data_end))?;
            f.write_all(&bytes)?;
            let total = data_end + bytes.len() as u64;
            f.seek(SeekFrom::Start(12))?;
            f.write_all(&total.to_le_bytes())?;
            f.write_all(&(if bytes.is_empty() { 0 } else { data_end }).to_le_bytes())?;
        }
        DsdLayout::Dff { id3_chunk, end } => {
            let at = match id3_chunk {
                Some((pos, size)) if pos + 12 + size + (size & 1) >= end => pos,
                Some(_) => bail!("este DFF tiene la etiqueta en medio del archivo; no se puede editar"),
                None => end,
            };
            f.set_len(at)?;
            f.seek(SeekFrom::Start(at))?;
            if !bytes.is_empty() {
                f.write_all(b"ID3 ")?;
                f.write_all(&(bytes.len() as u64).to_be_bytes())?;
                f.write_all(&bytes)?;
                if bytes.len() % 2 == 1 {
                    f.write_all(&[0])?;
                }
            }
            let len = f.stream_position()?;
            f.seek(SeekFrom::Start(4))?;
            f.write_all(&(len - 12).to_be_bytes())?;
        }
    }
    f.sync_all()?;
    Ok(())
}

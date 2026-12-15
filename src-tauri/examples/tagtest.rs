//! Prueba del editor de etiquetas: escribe, relee y comprueba versión de ID3 y audio.
//! Uso: cargo run --example tagtest -- <carpeta temporal> <archivo.m4a> <fixtures de wavicle>
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use bandolier_lib::tags::{self, TagPatch};

fn write_dsf(path: &Path, rate: u32, secs: f64, freq: f64, amp: f64) {
    let ch = 2usize;
    let n = (rate as f64 * secs) as usize; // bits por canal
    let bytes_per_ch = n / 8;
    let block = 4096usize;
    let blocks = bytes_per_ch.div_ceil(block);
    // Modulador sigma-delta de segundo orden.
    let mut chans: Vec<Vec<u8>> = vec![vec![0u8; blocks * block]; ch];
    for (c, data) in chans.iter_mut().enumerate() {
        let (mut i1, mut i2, mut y) = (0.0f64, 0.0f64, 0.0f64);
        for k in 0..n {
            let x = amp * (2.0 * std::f64::consts::PI * freq * k as f64 / rate as f64 + c as f64).sin();
            i1 += x - y;
            i2 += i1 - y;
            y = if i2 >= 0.0 { 1.0 } else { -1.0 };
            if y > 0.0 {
                data[k / 8] |= 1 << (k % 8); // DSF: LSB primero
            }
        }
    }
    let data_len = (blocks * block * ch) as u64;
    let mut f = fs::File::create(path).unwrap();
    let total = 28 + 52 + 12 + data_len;
    f.write_all(b"DSD ").unwrap();
    f.write_all(&28u64.to_le_bytes()).unwrap();
    f.write_all(&total.to_le_bytes()).unwrap();
    f.write_all(&0u64.to_le_bytes()).unwrap();
    f.write_all(b"fmt ").unwrap();
    f.write_all(&52u64.to_le_bytes()).unwrap();
    for v in [1u32, 0, 2, ch as u32, rate, 1] {
        f.write_all(&v.to_le_bytes()).unwrap();
    }
    f.write_all(&(n as u64).to_le_bytes()).unwrap();
    f.write_all(&(block as u32).to_le_bytes()).unwrap();
    f.write_all(&0u32.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&(data_len + 12).to_le_bytes()).unwrap();
    for b in 0..blocks {
        for c in &chans {
            f.write_all(&c[b * block..(b + 1) * block]).unwrap();
        }
    }
}

fn write_wav(path: &Path, rate: u32, samples: &[i16]) {
    let mut f = fs::File::create(path).unwrap();
    let data_len = (samples.len() * 2) as u32;
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&2u16.to_le_bytes()).unwrap();
    f.write_all(&rate.to_le_bytes()).unwrap();
    f.write_all(&(rate * 4).to_le_bytes()).unwrap();
    f.write_all(&4u16.to_le_bytes()).unwrap();
    f.write_all(&16u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data_len.to_le_bytes()).unwrap();
    for s in samples {
        f.write_all(&s.to_le_bytes()).unwrap();
    }
}


fn mp3_with_id3(path: &Path, ver: u8) {
    let mut v = Vec::new();
    // TIT2 = "Viejo"
    let mut frame = Vec::new();
    if ver == 2 {
        frame.extend_from_slice(b"TT2");
        frame.extend_from_slice(&[0, 0, 6]);
    } else {
        frame.extend_from_slice(b"TIT2");
        frame.extend_from_slice(&[0, 0, 0, 6, 0, 0]);
    }
    frame.push(0);
    frame.extend_from_slice(b"Viejo");
    let n = frame.len();
    v.extend_from_slice(&[b'I', b'D', b'3', ver, 0, 0, 0, 0, (n >> 7) as u8 & 0x7f, n as u8 & 0x7f]);
    v.extend(frame);
    for _ in 0..40 {
        let mut f = vec![0u8; 417];
        f[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        v.extend(f);
    }
    fs::write(path, v).unwrap();
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(&a[1]);
    fs::create_dir_all(&dir).unwrap();
    let mut files: Vec<PathBuf> = Vec::new();
    for v in [2u8, 3, 4] {
        let p = dir.join(format!("id3v2{v}.mp3"));
        mp3_with_id3(&p, v);
        files.push(p);
    }
    let wav = dir.join("tono.wav");
    let samples: Vec<i16> = (0..44100 * 4).map(|i| ((i as f64 * 0.05).sin() * 8000.0) as i16).collect();
    write_wav(&wav, 44100, &samples);
    files.push(wav);
    let dsf = dir.join("tono.dsf");
    write_dsf(&dsf, 2_822_400, 1.0, 1000.0, 0.5);
    files.push(dsf);
    let m4a = dir.join("alac.m4a");
    fs::copy(&a[2], &m4a).unwrap();
    files.push(m4a);
    for n in ["int24_stereo.wv", "f32_stereo.wv"] {
        let p = dir.join(n);
        fs::copy(Path::new(&a[3]).join(n), &p).unwrap();
        files.push(p);
    }
    let cover = vec![0xFFu8, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 0xFF, 0xD9];
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&cover);
    for f in &files {
        let before = match tags::read(f) { Ok(b) => b, Err(e) => { println!("{:?} lectura: {e}", f.file_name().unwrap()); continue; } };
        let mut fields = BTreeMap::new();
        fields.insert("title".to_string(), "Título nuevo ñ".to_string());
        fields.insert("artist".to_string(), "Artista".to_string());
        fields.insert("year".to_string(), "1999".to_string());
        fields.insert("track".to_string(), "3".to_string());
        fields.insert("trackTotal".to_string(), "12".to_string());
        fields.insert("comment".to_string(), "hola".to_string());
        let patch = TagPatch {
            fields,
            raw: None,
            pictures: Some(vec![tags::PictureData { kind: "front".into(), mime: "image/jpeg".into(), data: b64.clone() }]),
        };
        match tags::write(f, &patch, "2.3") {
            Ok(()) => {
                let after = tags::read(f).unwrap();
                println!(
                    "{:<18} {:<16} → {:<16} título={:?} año={:?} pista={:?}/{:?} portadas={}",
                    f.file_name().unwrap().to_string_lossy(),
                    before.format,
                    after.format,
                    after.fields.get("title"),
                    after.fields.get("year"),
                    after.fields.get("track"),
                    after.fields.get("trackTotal"),
                    after.pictures.len()
                );
            }
            Err(e) => println!("{:<18} ERROR {e}", f.file_name().unwrap().to_string_lossy()),
        }
    }
    let leftovers: Vec<_> = fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("bandolier-")).collect();
    println!("temporales sobrantes: {}", leftovers.len());
}

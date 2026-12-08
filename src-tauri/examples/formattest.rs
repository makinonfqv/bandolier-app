//! Prueba de formats nuevos sin hardware: DSD (DoP y PCM), WavPack y CUE.
//! Uso: cargo run --release --example formattest -- <carpeta temporal> [fixtures de wavicle]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use bandolier_lib::audio::decoder::{Decoder, OpenOpts};
use bandolier_lib::library;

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

fn decode_all(d: &mut Decoder) -> Vec<i32> {
    let mut all = Vec::new();
    let mut buf = Vec::new();
    while d.next_chunk(&mut buf).unwrap() {
        all.extend_from_slice(&buf);
    }
    all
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(&args[1]);
    fs::create_dir_all(&dir).unwrap();

    // ---- DSD
    let dsf = dir.join("tono.dsf");
    write_dsf(&dsf, 2_822_400, 2.0, 1000.0, 0.5);
    let mut d = Decoder::open(&dsf, OpenOpts { allow_dop: false }).unwrap();
    println!("DSD→PCM: {} Hz, {} ch, dsd_pcm={}", d.rate, d.channels, d.dsd_pcm);
    let pcm = decode_all(&mut d);
    let left: Vec<f64> = pcm.iter().step_by(2).map(|v| *v as f64 / 2147483648.0).collect();
    let mid = &left[left.len() / 4..left.len() * 3 / 4];
    let rms = (mid.iter().map(|v| v * v).sum::<f64>() / mid.len() as f64).sqrt();
    let zc = mid.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    let freq = zc as f64 / (mid.len() as f64 / d.rate as f64);
    println!("  fotogramas {} (esperado {}), rms {:.3} (seno 0,5 → 0,354), frecuencia {:.1} Hz", left.len(), 2 * d.rate, rms, freq);
    assert!((rms - 0.354).abs() < 0.03 && (freq - 1000.0).abs() < 5.0);
    let pos = d.seek(1.0).unwrap();
    let rest = decode_all(&mut d).len() / 2;
    println!("  seek 1 s → fotograma {pos}, quedan {rest}");

    let mut d = Decoder::open(&dsf, OpenOpts { allow_dop: true }).unwrap();
    println!("DoP: {} Hz, {} bits, dop={}", d.rate, d.bits, d.dop);
    let dop = decode_all(&mut d);
    let markers: Vec<u32> = dop.iter().step_by(2).take(4).map(|v| (*v as u32) >> 24).collect();
    println!("  marcadores {:02X?}, fotogramas {}", markers, dop.len() / 2);
    assert_eq!(markers, vec![0x05, 0xFA, 0x05, 0xFA]);
    assert!(dop.iter().all(|v| v & 0xFF == 0));

    // ---- WavPack
    if let Some(fix) = args.get(2) {
        for name in ["int16_mono.wv", "int24_stereo.wv", "int32_stereo.wv", "f32_stereo.wv"] {
            let p = Path::new(fix).join(name);
            let mut d = Decoder::open(&p, OpenOpts::default()).unwrap();
            let s = decode_all(&mut d);
            let peak = s.iter().map(|v| (*v as i64).abs()).max().unwrap_or(0) as f64 / 2147483648.0;
            println!("WavPack {name}: {} Hz {} bits {} ch, {} muestras, pico {:.3}", d.rate, d.bits, d.channels, s.len(), peak);
            let full = s.len() / d.channels;
            if full > 1000 {
                let mut d2 = Decoder::open(&p, OpenOpts::default()).unwrap();
                let half = full as f64 / 2.0 / d2.rate as f64;
                let pos = d2.seek(half).unwrap() as usize;
                let rest = decode_all(&mut d2);
                assert_eq!(&rest[..], &s[pos * d2.channels..], "seek exacto en {name}");
                println!("  seek a {pos}: OK, coincide muestra a muestra");
            }
        }
    }

    // ---- CUE
    let rate = 44100;
    let frames = rate as usize * 6;
    let samples: Vec<i16> = (0..frames * 2).map(|i| ((i / 2) as i32 % 30000 - 15000) as i16).collect();
    let cue_dir = dir.join("cue");
    fs::create_dir_all(&cue_dir).unwrap();
    write_wav(&cue_dir.join("Disco Completo.wav"), rate, &samples);
    fs::write(
        cue_dir.join("disco.cue"),
        "REM DATE 2001\nPERFORMER \"Artista\"\nTITLE \"Álbum CUE\"\nFILE \"disco completo.WAV\" WAVE\n  TRACK 01 AUDIO\n    TITLE \"Uno\"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    TITLE \"Dos\"\n    INDEX 01 00:02:00\n  TRACK 03 AUDIO\n    TITLE \"Tres\"\n    INDEX 00 00:03:70\n    INDEX 01 00:04:00\n",
    )
    .unwrap();
    let covers = dir.join("covers");
    fs::create_dir_all(&covers).unwrap();
    let tracks = library::scan(&[cue_dir.to_string_lossy().to_string()], &[], &covers, |_, _| {});
    let mut joined = Vec::new();
    for t in &tracks {
        println!("CUE: {} {:?} «{}» {} — {} [{:?}..{:?}] {:.2}s", t.album, t.track_number, t.title, t.artist, t.year.unwrap_or(0), t.start, t.end, t.duration);
        let mut d = Decoder::open_range(Path::new(&t.path), t.start, t.end, OpenOpts::default()).unwrap();
        joined.extend(decode_all(&mut d));
    }
    assert_eq!(tracks.len(), 3);
    let orig: Vec<i32> = samples.iter().map(|s| (*s as i32) << 16).collect();
    assert_eq!(joined, orig, "las pistas CUE unidas deben reproducir el archivo exacto");
    println!("CUE: las 3 pistas unidas = archivo original, muestra a muestra");
    println!("TODO OK");
}

//! Lectura de DSD (DSF y DSDIFF/DFF sin comprimir) y su salida como:
//! * DoP (DSD over PCM): 24 bits a rate/16 con marcadores 0x05/0xFA, para DACs
//!   que lo aceptan. Necesita una salida exclusiva sin procesamiento.
//! * PCM: decimación con un FIR (sinc con ventana Blackman) aplicado byte a
//!   byte mediante tablas, a 88,2 kHz (DSD64) o 176,4 kHz (DSD128 y superiores).

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{anyhow, bail, Result};

use super::decoder::{ReadSeek, Source};

/// Silencio DSD (patrón inactivo estándar).
const IDLE: u8 = 0x69;

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    /// DSF: bloques de `block` bytes por canal, bits LSB primero.
    Dsf { block: u64 },
    /// DFF: bytes intercalados por canal, MSB primero.
    Dff,
}

/// Datos básicos de un archivo DSD.
#[derive(Clone, Debug, Default)]
pub struct DsdInfo {
    pub dsd_rate: u32,
    pub channels: usize,
    /// Muestras de 1 bit por canal.
    pub samples: u64,
    /// Etiqueta ID3v2 completa (si existe).
    pub id3: Option<Vec<u8>>,
    /// Artista y título del chunk DIIN (DFF).
    pub diin_artist: Option<String>,
    pub diin_title: Option<String>,
}

struct Header {
    info: DsdInfo,
    layout: Layout,
    data_start: u64,
}

fn rd<const N: usize>(f: &mut impl Read) -> Result<[u8; N]> {
    let mut b = [0u8; N];
    f.read_exact(&mut b)?;
    Ok(b)
}

fn read_header(f: &mut (impl Read + Seek)) -> Result<Header> {
    let magic = rd::<4>(f)?;
    match &magic {
        b"DSD " => read_dsf(f),
        b"FRM8" => read_dff(f),
        _ => bail!("no es un archivo DSD"),
    }
}

fn read_dsf(f: &mut (impl Read + Seek)) -> Result<Header> {
    let _size = u64::from_le_bytes(rd(f)?);
    let _file_size = u64::from_le_bytes(rd(f)?);
    let meta_ptr = u64::from_le_bytes(rd(f)?);
    if &rd::<4>(f)? != b"fmt " {
        bail!("DSF sin chunk fmt");
    }
    let fmt_size = u64::from_le_bytes(rd(f)?);
    let fmt_start = f.stream_position()? - 12;
    let _version = u32::from_le_bytes(rd(f)?);
    let format_id = u32::from_le_bytes(rd(f)?);
    let _channel_type = u32::from_le_bytes(rd(f)?);
    let channels = u32::from_le_bytes(rd(f)?) as usize;
    let rate = u32::from_le_bytes(rd(f)?);
    let bits = u32::from_le_bytes(rd(f)?);
    let samples = u64::from_le_bytes(rd(f)?);
    let block = u32::from_le_bytes(rd(f)?) as u64;
    if format_id != 0 || bits != 1 || channels == 0 || block == 0 {
        bail!("DSF no soportado (formato {format_id}, {bits} bits)");
    }
    f.seek(SeekFrom::Start(fmt_start + fmt_size))?;
    if &rd::<4>(f)? != b"data" {
        bail!("DSF sin chunk data");
    }
    let _data_size = u64::from_le_bytes(rd(f)?);
    let data_start = f.stream_position()?;
    let mut id3 = None;
    if meta_ptr > 0 {
        let end = f.seek(SeekFrom::End(0))?;
        if meta_ptr < end && end - meta_ptr < 64 << 20 {
            f.seek(SeekFrom::Start(meta_ptr))?;
            let mut buf = Vec::new();
            f.take(end - meta_ptr).read_to_end(&mut buf)?;
            if buf.starts_with(b"ID3") {
                id3 = Some(buf);
            }
        }
    }
    Ok(Header {
        info: DsdInfo { dsd_rate: rate, channels, samples, id3, ..Default::default() },
        layout: Layout::Dsf { block },
        data_start,
    })
}

fn dff_string(b: &[u8]) -> Option<String> {
    if b.len() < 4 {
        return None;
    }
    let n = (u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize).min(b.len() - 4);
    let s = match std::str::from_utf8(&b[4..4 + n]) {
        Ok(s) => s.to_string(),
        Err(_) => b[4..4 + n].iter().map(|c| *c as char).collect(),
    };
    let s = s.trim_matches(char::from(0)).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn read_dff(f: &mut (impl Read + Seek)) -> Result<Header> {
    let frm_size = u64::from_be_bytes(rd(f)?);
    if &rd::<4>(f)? != b"DSD " {
        bail!("DFF inválido");
    }
    let end = 12 + frm_size;
    let mut info = DsdInfo::default();
    let mut data: Option<(u64, u64)> = None;
    let mut compressed = false;
    let mut pos = f.stream_position()?;
    while pos + 12 <= end {
        f.seek(SeekFrom::Start(pos))?;
        let id = rd::<4>(f)?;
        let size = u64::from_be_bytes(rd(f)?);
        let body = pos + 12;
        match &id {
            b"PROP" => {
                if &rd::<4>(f)? == b"SND " {
                    let mut p = body + 4;
                    while p + 12 <= body + size {
                        f.seek(SeekFrom::Start(p))?;
                        let sid = rd::<4>(f)?;
                        let ssize = u64::from_be_bytes(rd(f)?);
                        match &sid {
                            b"FS  " => info.dsd_rate = u32::from_be_bytes(rd(f)?),
                            b"CHNL" => info.channels = u16::from_be_bytes(rd(f)?) as usize,
                            b"CMPR" => compressed = &rd::<4>(f)? != b"DSD ",
                            _ => {}
                        }
                        p += 12 + ssize + (ssize & 1);
                    }
                }
            }
            b"DSD " => data = Some((body, size)),
            b"DST " => compressed = true,
            b"DIIN" => {
                let mut p = body;
                while p + 12 <= body + size {
                    f.seek(SeekFrom::Start(p))?;
                    let sid = rd::<4>(f)?;
                    let ssize = u64::from_be_bytes(rd(f)?);
                    if (&sid == b"DIAR" || &sid == b"DITI") && ssize < 1 << 16 {
                        let mut b = vec![0u8; ssize as usize];
                        f.read_exact(&mut b)?;
                        let s = dff_string(&b);
                        if &sid == b"DIAR" {
                            info.diin_artist = s;
                        } else {
                            info.diin_title = s;
                        }
                    }
                    p += 12 + ssize + (ssize & 1);
                }
            }
            b"ID3 " if size < 64 << 20 => {
                let mut b = vec![0u8; size as usize];
                f.read_exact(&mut b)?;
                if b.starts_with(b"ID3") {
                    info.id3 = Some(b);
                }
            }
            _ => {}
        }
        pos = body + size + (size & 1);
    }
    if compressed {
        bail!("DFF comprimido (DST) no soportado");
    }
    let (data_start, data_size) = data.ok_or_else(|| anyhow!("DFF sin datos DSD"))?;
    if info.channels == 0 || info.dsd_rate == 0 {
        bail!("DFF sin propiedades");
    }
    info.samples = data_size / info.channels as u64 * 8;
    Ok(Header { info, layout: Layout::Dff, data_start })
}

/// Lee solo la información (para la biblioteca).
pub fn probe(path: &Path) -> Result<DsdInfo> {
    let mut f = BufReader::new(File::open(path)?);
    Ok(read_header(&mut f)?.info)
}

/// Bytes de DSD por canal que consume cada muestra de salida PCM.
fn pcm_step(dsd_rate: u32) -> usize {
    // DSD64 → 88,2 kHz (32 bits = 4 bytes); DSD128 → 176,4 kHz (4 bytes);
    // DSD256 → 176,4 kHz (8 bytes); DSD512 → 176,4 kHz (16 bytes).
    let mult = (dsd_rate as f64 / 44100.0).round() as usize;
    if mult <= 128 { 4 } else { mult / 32 }
}

/// FIR de decimación: tablas de 256 entradas por byte de la ventana.
struct Fir {
    tables: Vec<[f32; 256]>,
    step: usize,
}

impl Fir {
    fn new(dsd_rate: u32) -> Self {
        let mult = (dsd_rate as f64 / 44100.0).round().max(1.0) as usize;
        let step = pcm_step(dsd_rate);
        let (nbits, cutoff) = match mult {
            0..=64 => (1536, 26_000.0),
            65..=128 => (2048, 30_000.0),
            129..=256 => (3072, 30_000.0),
            _ => (4096, 30_000.0),
        };
        let fc = cutoff / dsd_rate as f64;
        let m = (nbits - 1) as f64;
        let mut c: Vec<f64> = (0..nbits)
            .map(|i| {
                let x = i as f64 - m / 2.0;
                let sinc = if x == 0.0 { 2.0 * fc } else { (2.0 * std::f64::consts::PI * fc * x).sin() / (std::f64::consts::PI * x) };
                let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / m).cos()
                    + 0.08 * (4.0 * std::f64::consts::PI * i as f64 / m).cos();
                sinc * w
            })
            .collect();
        let sum: f64 = c.iter().sum();
        c.iter_mut().for_each(|v| *v /= sum);
        let tables = (0..nbits / 8)
            .map(|k| {
                let mut t = [0f32; 256];
                for (b, slot) in t.iter_mut().enumerate() {
                    let mut acc = 0.0;
                    for j in 0..8 {
                        let bit = (b >> (7 - j)) & 1;
                        acc += c[k * 8 + j] * if bit == 1 { 1.0 } else { -1.0 };
                    }
                    *slot = acc as f32;
                }
                t
            })
            .collect();
        Fir { tables, step }
    }

    fn len(&self) -> usize {
        self.tables.len()
    }
}

pub struct DsdSource {
    file: BufReader<Box<dyn ReadSeek>>,
    layout: Layout,
    data_start: u64,
    /// Bytes por canal en total.
    total_bytes: u64,
    /// Bytes por canal ya leídos.
    pos_bytes: u64,
    pub channels: usize,
    pub dsd_rate: u32,
    pub dop: bool,
    pub out_rate: u32,
    pub out_bits: u32,
    marker: bool,
    fir: Option<Fir>,
    /// Historia por canal para el FIR (bytes MSB primero).
    hist: Vec<Vec<u8>>,
    chans: Vec<Vec<u8>>,
    raw: Vec<u8>,
}

impl DsdSource {
    pub fn open(input: Box<dyn ReadSeek>, dop: bool) -> Result<Self> {
        let mut file = BufReader::with_capacity(1 << 16, input);
        let h = read_header(&mut file)?;
        let info = h.info;
        let (out_rate, out_bits, fir) = if dop {
            (info.dsd_rate / 16, 24, None)
        } else {
            let fir = Fir::new(info.dsd_rate);
            (info.dsd_rate / (fir.step as u32 * 8), 24, Some(fir))
        };
        let mut s = DsdSource {
            file,
            layout: h.layout,
            data_start: h.data_start,
            total_bytes: info.samples / 8,
            pos_bytes: 0,
            channels: info.channels,
            dsd_rate: info.dsd_rate,
            dop,
            out_rate,
            out_bits,
            marker: false,
            fir,
            hist: vec![Vec::new(); info.channels],
            chans: vec![Vec::new(); info.channels],
            raw: Vec::new(),
        };
        s.reset_filter();
        s.locate(0)?;
        Ok(s)
    }

    fn reset_filter(&mut self) {
        if let Some(fir) = &self.fir {
            let pre = fir.len() - fir.step;
            for h in &mut self.hist {
                h.clear();
                h.resize(pre, IDLE);
            }
        }
    }

    /// Coloca el archivo para leer desde el byte `byte` (por canal).
    /// En DSF se va al inicio del bloque; `read_bytes` salta el resto con `pos_bytes % block`.
    fn locate(&mut self, byte: u64) -> Result<()> {
        self.pos_bytes = byte.min(self.total_bytes);
        let off = match self.layout {
            Layout::Dff => self.pos_bytes * self.channels as u64,
            Layout::Dsf { block } => (self.pos_bytes / block) * block * self.channels as u64,
        };
        self.file.seek(SeekFrom::Start(self.data_start + off))?;
        Ok(())
    }

    /// Lee hasta 4096 bytes por canal en `self.chans` (MSB primero).
    fn read_bytes(&mut self) -> Result<usize> {
        let remaining = self.total_bytes.saturating_sub(self.pos_bytes);
        if remaining == 0 {
            return Ok(0);
        }
        let ch = self.channels;
        for c in &mut self.chans {
            c.clear();
        }
        match self.layout {
            Layout::Dff => {
                let n = remaining.min(4096) as usize;
                self.raw.resize(n * ch, 0);
                self.file.read_exact(&mut self.raw)?;
                for (i, b) in self.raw.iter().enumerate() {
                    self.chans[i % ch].push(*b);
                }
                self.pos_bytes += n as u64;
                Ok(n)
            }
            Layout::Dsf { block } => {
                let block = block as usize;
                let in_block = (self.pos_bytes % block as u64) as usize;
                self.raw.resize(block * ch, 0);
                self.file.read_exact(&mut self.raw)?;
                let n = (block - in_block).min(remaining as usize);
                for c in 0..ch {
                    let src = &self.raw[c * block + in_block..c * block + in_block + n];
                    self.chans[c].extend(src.iter().map(|b| b.reverse_bits()));
                }
                self.pos_bytes += n as u64;
                Ok(n)
            }
        }
    }
}

impl Source for DsdSource {
    fn next(&mut self, out: &mut Vec<i32>) -> Result<bool> {
        out.clear();
        let ch = self.channels;
        loop {
            let n = self.read_bytes()?;
            if n == 0 {
                return Ok(false);
            }
            if self.dop {
                // 2 bytes DSD por canal y fotograma.
                let frames = n / 2;
                out.reserve(frames * ch);
                for i in 0..frames {
                    let m: i32 = if self.marker { 0xFA } else { 0x05 };
                    self.marker = !self.marker;
                    for c in 0..ch {
                        let b = &self.chans[c];
                        let v = (m << 16) | ((b[2 * i] as i32) << 8) | b[2 * i + 1] as i32;
                        out.push(v << 8);
                    }
                }
            } else {
                let fir = self.fir.as_ref().unwrap();
                let (len, step) = (fir.len(), fir.step);
                let mut per: Vec<Vec<i32>> = Vec::with_capacity(ch);
                for c in 0..ch {
                    let h = &mut self.hist[c];
                    h.extend_from_slice(&self.chans[c]);
                    let mut v = Vec::new();
                    let mut p = 0;
                    while p + len <= h.len() {
                        let w = &h[p..p + len];
                        let mut acc = 0f32;
                        for (k, t) in fir.tables.iter().enumerate() {
                            acc += t[w[k] as usize];
                        }
                        v.push((acc as f64 * 2147483648.0).clamp(i32::MIN as f64, i32::MAX as f64) as i32);
                        p += step;
                    }
                    h.drain(..p);
                    per.push(v);
                }
                let frames = per.iter().map(|v| v.len()).min().unwrap_or(0);
                out.reserve(frames * ch);
                for i in 0..frames {
                    for v in &per {
                        out.push(v[i]);
                    }
                }
            }
            if !out.is_empty() {
                return Ok(true);
            }
        }
    }

    fn seek_frame(&mut self, frame: u64) -> Result<u64> {
        let bytes_per_frame = if self.dop { 2 } else { self.fir.as_ref().unwrap().step as u64 };
        let target = (frame * bytes_per_frame).min(self.total_bytes);
        // El DAC se resincroniza con cualquier secuencia alternada de marcadores.
        self.reset_filter();
        self.locate(target)?;
        Ok(target / bytes_per_frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fir_dc_gain() {
        let fir = Fir::new(2_822_400);
        // Todo unos → +1; todo ceros → −1.
        let ones: f32 = fir.tables.iter().map(|t| t[255]).sum();
        let zeros: f32 = fir.tables.iter().map(|t| t[0]).sum();
        assert!((ones - 1.0).abs() < 1e-4 && (zeros + 1.0).abs() < 1e-4);
        // El patrón inactivo debe quedar cerca de 0.
        let idle: f32 = fir.tables.iter().map(|t| t[IDLE as usize]).sum();
        assert!(idle.abs() < 0.05, "idle {idle}");
        assert_eq!(fir.step, 4);
    }
}

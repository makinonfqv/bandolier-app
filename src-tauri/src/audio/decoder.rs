//! Decodificación a muestras enteras de 32 bits alineadas a la izquierda (una
//! muestra de 16 bits queda como `s16 << 16`), para que el camino sin
//! procesamiento sea exacto: el backend solo desplaza a la profundidad del DAC.
//!
//! Fuentes:
//! * Symphonia: FLAC, ALAC, WAV, AIFF, MP3, AAC, OGG Vorbis; Opus (contenedor
//!   Ogg de Symphonia + decodificador `opus-decoder`).
//! * APE (`ape-decoder`), WavPack (`wavicle`): Rust puro.
//! * DSD (DSF/DFF): lector propio; sale como DoP (bit-perfect) o convertido a PCM.
//!
//! Los rangos de pistas CUE (`start`/`end`) se aplican aquí.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{anyhow, bail, Result};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder as SymDecoder, DecoderOptions, CODEC_TYPE_NULL, CODEC_TYPE_OPUS};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

use super::dsd::DsdSource;
use crate::net::http::{is_remote, HttpSource};

#[derive(Clone, Copy, Default)]
pub struct OpenOpts {
    /// Entregar DSD como DoP (solo con salida exclusiva y sin procesamiento).
    pub allow_dop: bool,
    /// Radio por Internet: flujo continuo, sin saltos.
    pub live: bool,
}

/// Archivo local o recurso HTTP.
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

pub(crate) enum Input {
    File(File),
    Http(HttpSource),
}

impl Input {
    fn open(path: &Path, live: bool) -> Result<(Self, String)> {
        let p = path.to_string_lossy();
        if is_remote(&p) {
            let h = HttpSource::open(&p, live)?;
            let ext = h.ext();
            Ok((Input::Http(h), ext))
        } else {
            Ok((Input::File(File::open(path)?), ext_of(path)))
        }
    }
    fn boxed(self) -> Box<dyn ReadSeek> {
        match self {
            Input::File(f) => Box::new(f),
            Input::Http(h) => Box::new(h),
        }
    }
}

/// Una fuente concreta de muestras.
pub(crate) trait Source: Send {
    /// Siguiente bloque intercalado. `false` = fin.
    fn next(&mut self, out: &mut Vec<i32>) -> Result<bool>;
    /// Va al fotograma `frame` (exacto). Devuelve el fotograma alcanzado.
    fn seek_frame(&mut self, frame: u64) -> Result<u64>;
}

pub struct Decoder {
    inner: Box<dyn Source>,
    pub rate: u32,
    pub channels: usize,
    pub bits: u32,
    /// La salida es DoP: no se debe procesar ni remuestrear.
    pub dop: bool,
    /// DSD convertido a PCM.
    pub dsd_pcm: bool,
    start: u64,
    end: Option<u64>,
    pos: u64,
}

fn ext_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

impl Decoder {
    pub fn open(path: &Path, opts: OpenOpts) -> Result<Self> {
        Self::open_range(path, None, None, opts)
    }

    /// Abre `path`, limitado al rango `[start, end)` en segundos (pistas CUE).
    pub fn open_range(path: &Path, start: Option<f64>, end: Option<f64>, opts: OpenOpts) -> Result<Self> {
        let (input, ext) = Input::open(path, opts.live)?;
        let (inner, rate, channels, bits, dop, dsd_pcm): (Box<dyn Source>, u32, usize, u32, bool, bool) = match ext.as_str() {
            "ape" => {
                let s = ApeSource::open(input.boxed())?;
                let (r, c, b) = (s.rate, s.channels, s.bits);
                (Box::new(s), r, c, b, false, false)
            }
            "wv" => {
                let s = WvSource::open(input.boxed())?;
                let (r, c, b) = (s.rate, s.channels, s.bits);
                (Box::new(s), r, c, b, false, false)
            }
            "dsf" | "dff" => {
                let s = DsdSource::open(input.boxed(), opts.allow_dop)?;
                let (r, c, b, d) = (s.out_rate, s.channels, s.out_bits, s.dop);
                (Box::new(s), r, c, b, d, !d)
            }
            _ => {
                let s = SymSource::open(input, &ext)?;
                let (r, c, b) = (s.rate, s.channels, s.bits);
                (Box::new(s), r, c, b, false, false)
            }
        };
        let mut d = Decoder { inner, rate, channels, bits, dop, dsd_pcm, start: 0, end: None, pos: 0 };
        if let Some(s) = start.filter(|s| *s > 0.0) {
            let frame = (s * rate as f64).round() as u64;
            d.pos = d.inner.seek_frame(frame)?;
            d.start = frame;
        }
        d.end = end.map(|e| (e * rate as f64).round() as u64);
        Ok(d)
    }

    /// Salta a `seconds` dentro de la pista. Devuelve la posición en fotogramas (relativa).
    pub fn seek(&mut self, seconds: f64) -> Result<u64> {
        let target = self.start + (seconds.max(0.0) * self.rate as f64).round() as u64;
        let target = match self.end {
            Some(e) => target.min(e.saturating_sub(1)),
            None => target,
        };
        self.pos = self.inner.seek_frame(target)?;
        Ok(self.pos.saturating_sub(self.start))
    }

    pub fn next_chunk(&mut self, out: &mut Vec<i32>) -> Result<bool> {
        if let Some(end) = self.end {
            if self.pos >= end {
                return Ok(false);
            }
        }
        if !self.inner.next(out)? {
            return Ok(false);
        }
        let ch = self.channels.max(1);
        let frames = (out.len() / ch) as u64;
        if let Some(end) = self.end {
            if self.pos + frames > end {
                out.truncate(((end - self.pos) as usize) * ch);
            }
        }
        self.pos += (out.len() / ch) as u64;
        Ok(!out.is_empty() || self.end.map(|e| self.pos < e).unwrap_or(true))
    }
}

// ------------------------------------------------------------------ Symphonia

enum Codec {
    Sym(Box<dyn SymDecoder>),
    Opus(opus_decoder::OpusDecoder, Vec<f32>),
}

struct SymSource {
    format: Box<dyn FormatReader>,
    codec: Codec,
    track_id: u32,
    rate: u32,
    channels: usize,
    bits: u32,
    time_base: Option<TimeBase>,
    skip_frames: u64,
    sample_buf: Option<SampleBuffer<i32>>,
}

impl SymSource {
    fn open(input: Input, ext: &str) -> Result<Self> {
        let src: Box<dyn symphonia::core::io::MediaSource> = match input {
            Input::File(f) => Box::new(f),
            Input::Http(h) => Box::new(h),
        };
        let mss = MediaSourceStream::new(src, Default::default());
        let mut hint = Hint::new();
        if !ext.is_empty() {
            hint.with_extension(if ext == "opus" { "ogg" } else { ext });
        }
        let fmt_opts = FormatOptions { enable_gapless: true, ..Default::default() };
        let probed = symphonia::default::get_probe().format(&hint, mss, &fmt_opts, &MetadataOptions::default())?;
        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| anyhow!("el archivo no tiene pistas de audio"))?;
        let params = track.codec_params.clone();
        let rate = params.sample_rate.ok_or_else(|| anyhow!("frecuencia desconocida"))?;
        let channels = params.channels.map(|c| c.count()).unwrap_or(2);
        let (codec, bits) = if params.codec == CODEC_TYPE_OPUS {
            let dec = opus_decoder::OpusDecoder::new(48_000, channels.min(2)).map_err(|e| anyhow!("Opus: {e:?}"))?;
            (Codec::Opus(dec, vec![0.0; 5760 * channels.min(2)]), 24)
        } else {
            let dec = symphonia::default::get_codecs().make(&params, &DecoderOptions::default())?;
            (Codec::Sym(dec), params.bits_per_sample.unwrap_or(16))
        };
        let channels = if matches!(codec, Codec::Opus(..)) { channels.min(2) } else { channels };
        Ok(SymSource {
            track_id: track.id,
            format,
            codec,
            rate,
            channels,
            bits,
            time_base: params.time_base,
            skip_frames: 0,
            sample_buf: None,
        })
    }

    fn ts_to_frames(&self, ts: u64) -> u64 {
        match self.time_base {
            Some(tb) => {
                let t = tb.calc_time(ts);
                ((t.seconds as f64 + t.frac) * self.rate as f64).round() as u64
            }
            None => ts,
        }
    }
}

impl Source for SymSource {
    fn seek_frame(&mut self, frame: u64) -> Result<u64> {
        let secs = frame as f64 / self.rate as f64;
        let seeked = self
            .format
            .seek(SeekMode::Accurate, SeekTo::Time { time: Time::from(secs), track_id: Some(self.track_id) })?;
        match &mut self.codec {
            Codec::Sym(d) => d.reset(),
            Codec::Opus(d, _) => d.reset(),
        }
        // Las marcas vienen en la base de tiempo del contenedor (en MP4 no
        // siempre es la frecuencia de muestreo): pasar a fotogramas.
        let required = self.ts_to_frames(seeked.required_ts);
        let actual = self.ts_to_frames(seeked.actual_ts);
        self.skip_frames = required.saturating_sub(actual);
        Ok(required)
    }

    fn next(&mut self, out: &mut Vec<i32>) -> Result<bool> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
                Err(SymError::ResetRequired) => {
                    if let Codec::Sym(d) = &mut self.codec {
                        d.reset();
                    }
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            out.clear();
            match &mut self.codec {
                Codec::Sym(dec) => {
                    let decoded = match dec.decode(&packet) {
                        Ok(d) => d,
                        Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue, // paquete dañado
                        Err(e) => return Err(e.into()),
                    };
                    let spec = *decoded.spec();
                    let cap = decoded.capacity();
                    if self.sample_buf.as_ref().map(|b| b.capacity() < cap).unwrap_or(true) {
                        self.sample_buf = Some(SampleBuffer::<i32>::new(cap as u64, spec));
                    }
                    let buf = self.sample_buf.as_mut().unwrap();
                    buf.copy_interleaved_ref(decoded);
                    out.extend_from_slice(buf.samples());
                }
                Codec::Opus(dec, fbuf) => {
                    let n = match dec.decode_float(&packet.data, fbuf, false) {
                        Ok(n) => n,
                        Err(_) => continue,
                    };
                    let ch = self.channels;
                    let start = (packet.trim_start as usize).min(n);
                    let end = n.saturating_sub(packet.trim_end as usize).max(start);
                    out.extend(
                        fbuf[start * ch..end * ch]
                            .iter()
                            .map(|v| (*v as f64 * 2147483648.0).clamp(i32::MIN as f64, i32::MAX as f64) as i32),
                    );
                }
            }
            if self.skip_frames > 0 {
                let frames = (out.len() / self.channels) as u64;
                let skip = self.skip_frames.min(frames);
                self.skip_frames -= skip;
                out.drain(..(skip as usize * self.channels));
            }
            if out.is_empty() {
                continue;
            }
            return Ok(true);
        }
    }
}

// ------------------------------------------------------------------ APE

struct ApeSource {
    dec: ape_decoder::ApeDecoder<BufReader<Box<dyn ReadSeek>>>,
    next_frame: u32,
    skip: usize,
    rate: u32,
    channels: usize,
    bits: u32,
    bytes_per_sample: usize,
    big_endian: bool,
}

impl ApeSource {
    fn open(input: Box<dyn ReadSeek>) -> Result<Self> {
        let dec = ape_decoder::ApeDecoder::new(BufReader::new(input)).map_err(|e| anyhow!("APE: {e:?}"))?;
        let info = dec.info().clone();
        Ok(ApeSource {
            rate: info.sample_rate,
            channels: info.channels as usize,
            bits: info.bits_per_sample as u32,
            bytes_per_sample: info.bytes_per_sample as usize,
            big_endian: info.is_big_endian,
            dec,
            next_frame: 0,
            skip: 0,
        })
    }
}

/// Bytes PCM (LE o BE; 8 bits sin signo) → i32 alineado a la izquierda.
fn pcm_bytes_to_i32(bytes: &[u8], bps: usize, big_endian: bool, out: &mut Vec<i32>) {
    out.clear();
    out.reserve(bytes.len() / bps.max(1));
    for c in bytes.chunks_exact(bps) {
        let v: i32 = match (bps, big_endian) {
            (1, _) => ((c[0] as i32) - 128) << 24,
            (2, false) => (i16::from_le_bytes([c[0], c[1]]) as i32) << 16,
            (2, true) => (i16::from_be_bytes([c[0], c[1]]) as i32) << 16,
            (3, false) => i32::from_le_bytes([0, c[0], c[1], c[2]]),
            (3, true) => i32::from_be_bytes([c[0], c[1], c[2], 0]),
            (4, false) => i32::from_le_bytes([c[0], c[1], c[2], c[3]]),
            (4, true) => i32::from_be_bytes([c[0], c[1], c[2], c[3]]),
            _ => 0,
        };
        out.push(v);
    }
}

impl Source for ApeSource {
    fn next(&mut self, out: &mut Vec<i32>) -> Result<bool> {
        if self.next_frame >= self.dec.total_frames() {
            return Ok(false);
        }
        let bytes = self.dec.decode_frame(self.next_frame).map_err(|e| anyhow!("APE: {e:?}"))?;
        self.next_frame += 1;
        let align = self.bytes_per_sample * self.channels;
        let skip = (self.skip * align).min(bytes.len());
        self.skip = 0;
        pcm_bytes_to_i32(&bytes[skip..], self.bytes_per_sample, self.big_endian, out);
        Ok(true)
    }

    fn seek_frame(&mut self, frame: u64) -> Result<u64> {
        let r = self.dec.seek(frame).map_err(|e| anyhow!("APE: {e:?}"))?;
        self.next_frame = r.frame_index;
        self.skip = r.skip_samples as usize;
        Ok(r.actual_sample)
    }
}

// ------------------------------------------------------------------ WavPack

struct WvSource {
    file: BufReader<Box<dyn ReadSeek>>,
    rate: u32,
    channels: usize,
    bits: u32,
    is_float: bool,
    skip: usize,
    pending: Option<Vec<i32>>,
}

/// Lee el siguiente bloque WavPack: (bytes, índice del primer fotograma, fotogramas).
fn read_wv_block(f: &mut BufReader<Box<dyn ReadSeek>>) -> Result<Option<(Vec<u8>, u64, u32)>> {
    let mut head = [0u8; 32];
    match f.read_exact(&mut head) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    if &head[0..4] != b"wvpk" {
        return Ok(None); // etiquetas APE/ID3 al final
    }
    let h = wavicle::BlockHeader::parse(&head).map_err(|e| anyhow!("WavPack: {e:?}"))?;
    let mut block = head.to_vec();
    block.resize(h.block_len(), 0);
    f.read_exact(&mut block[32..])?;
    Ok(Some((block, h.block_index, h.block_samples)))
}

impl WvSource {
    fn open(input: Box<dyn ReadSeek>) -> Result<Self> {
        let mut file = BufReader::new(input);
        loop {
            let Some((block, _, n)) = read_wv_block(&mut file)? else { bail!("WavPack sin audio") };
            if n == 0 {
                continue;
            }
            let d = wavicle::decode_stream(&block).map_err(|e| anyhow!("WavPack: {e:?}"))?;
            let mut s = WvSource {
                file,
                rate: d.sample_rate,
                channels: d.channels as usize,
                bits: d.bits_per_sample,
                is_float: d.is_float,
                skip: 0,
                pending: None,
            };
            s.pending = Some(s.convert(d.samples));
            return Ok(s);
        }
    }

    fn convert(&self, samples: Vec<i32>) -> Vec<i32> {
        if self.is_float {
            samples
                .into_iter()
                .map(|v| (f32::from_bits(v as u32) as f64 * 2147483648.0).clamp(i32::MIN as f64, i32::MAX as f64) as i32)
                .collect()
        } else {
            let shift = 32u32.saturating_sub(self.bits);
            samples.into_iter().map(|v| v.wrapping_shl(shift)).collect()
        }
    }
}

impl Source for WvSource {
    fn next(&mut self, out: &mut Vec<i32>) -> Result<bool> {
        let mut data = match self.pending.take() {
            Some(p) => p,
            None => loop {
                let Some((block, _, n)) = read_wv_block(&mut self.file)? else { return Ok(false) };
                if n == 0 {
                    continue;
                }
                let d = wavicle::decode_stream(&block).map_err(|e| anyhow!("WavPack: {e:?}"))?;
                break self.convert(d.samples);
            },
        };
        let skip = (self.skip * self.channels).min(data.len());
        self.skip = 0;
        data.drain(..skip);
        *out = data;
        Ok(true)
    }

    fn seek_frame(&mut self, frame: u64) -> Result<u64> {
        self.file.seek(SeekFrom::Start(0))?;
        self.pending = None;
        let mut pos = 0u64;
        // Solo se leen las cabeceras de 32 bytes; el cuerpo de cada bloque se salta.
        loop {
            let mut head = [0u8; 32];
            if self.file.read_exact(&mut head).is_err() || &head[0..4] != b"wvpk" {
                return Ok(frame);
            }
            let h = wavicle::BlockHeader::parse(&head).map_err(|e| anyhow!("WavPack: {e:?}"))?;
            let (idx, n) = (h.block_index, h.block_samples as u64);
            if n > 0 && frame < idx + n {
                self.file.seek(SeekFrom::Start(pos))?;
                self.skip = frame.saturating_sub(idx) as usize;
                return Ok(frame.max(idx));
            }
            let len = h.block_len() as u64;
            self.file.seek_relative(len as i64 - 32)?;
            pos += len;
        }
    }
}

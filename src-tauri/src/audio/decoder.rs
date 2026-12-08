//! Decodificación con Symphonia a muestras enteras de 32 bits alineadas a la
//! izquierda (una muestra de 16 bits queda como `s16 << 16`). Así el camino
//! sin procesamiento es exacto: el backend solo desplaza a la profundidad del DAC.

use std::fs::File;
use std::path::Path;

use anyhow::{anyhow, Result};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder as SymDecoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

pub struct Decoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn SymDecoder>,
    track_id: u32,
    pub rate: u32,
    pub channels: usize,
    pub bits: u32,
    /// Fotogramas a descartar tras una búsqueda (para que sea exacta).
    skip_frames: u64,
    time_base: Option<TimeBase>,
    sample_buf: Option<SampleBuffer<i32>>,
}

impl Decoder {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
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
        let decoder = symphonia::default::get_codecs().make(&params, &DecoderOptions::default())?;
        let rate = params.sample_rate.ok_or_else(|| anyhow!("frecuencia desconocida"))?;
        let channels = params.channels.map(|c| c.count()).unwrap_or(2);
        let bits = params.bits_per_sample.unwrap_or(16);
        Ok(Decoder {
            track_id: track.id,
            format,
            decoder,
            rate,
            channels,
            bits,
            skip_frames: 0,
            time_base: params.time_base,
            sample_buf: None,
        })
    }

    /// Salta a `seconds`. Devuelve la posición real en fotogramas.
    pub fn seek(&mut self, seconds: f64) -> Result<u64> {
        let seeked = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time { time: Time::from(seconds.max(0.0)), track_id: Some(self.track_id) },
        )?;
        self.decoder.reset();
        // Las marcas de tiempo vienen en la base de tiempo del contenedor
        // (en MP4 no siempre es la frecuencia de muestreo): pasar a fotogramas.
        let to_frames = |ts: u64| -> u64 {
            match self.time_base {
                Some(tb) => {
                    let t = tb.calc_time(ts);
                    ((t.seconds as f64 + t.frac) * self.rate as f64).round() as u64
                }
                None => ts,
            }
        };
        let required = to_frames(seeked.required_ts);
        let actual = to_frames(seeked.actual_ts);
        self.skip_frames = required.saturating_sub(actual);
        Ok(required)
    }

    /// Siguiente bloque de muestras intercaladas. `None` = fin del archivo.
    pub fn next_chunk(&mut self, out: &mut Vec<i32>) -> Result<bool> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(d) => d,
                Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue, // paquete dañado: se omite
                Err(e) => return Err(e.into()),
            };
            let spec = *decoded.spec();
            let cap = decoded.capacity() as u64;
            let needs_new = self.sample_buf.as_ref().map(|b| b.capacity() < cap as usize).unwrap_or(true);
            if needs_new {
                self.sample_buf = Some(SampleBuffer::<i32>::new(cap, spec));
            }
            let buf = self.sample_buf.as_mut().unwrap();
            buf.copy_interleaved_ref(decoded);
            let mut samples = buf.samples();
            if self.skip_frames > 0 {
                let frames = (samples.len() / self.channels) as u64;
                let skip = self.skip_frames.min(frames);
                self.skip_frames -= skip;
                samples = &samples[(skip as usize * self.channels)..];
                if samples.is_empty() {
                    continue;
                }
            }
            out.clear();
            out.extend_from_slice(samples);
            return Ok(true);
        }
    }
}

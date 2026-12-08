//! Salida de audio. El motor escribe muestras i32 en un búfer compartido y
//! cada backend las consume en su propio hilo:
//!
//! * Linux: ALSA. `hw:` (exclusivo, sin remuestreo, bit-perfect) o
//!   `default`/`plughw:` (compartido, ALSA/PipeWire convierten).
//! * Windows: WASAPI exclusivo (formato entero a la frecuencia de la pista) o
//!   compartido con conversión de Windows.
//! * macOS: cpal/Core Audio (solo para desarrollo).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::Result;
use parking_lot::{Condvar, Mutex};
use serde::Serialize;

pub struct Shared {
    ring: Mutex<VecDeque<i32>>,
    space: Condvar,
    pub consumed_frames: AtomicU64,
    pub paused: AtomicBool,
    pub stop: AtomicBool,
    pub channels: std::sync::atomic::AtomicUsize,
    pub capacity: std::sync::atomic::AtomicUsize,
    /// El backend detectó un error irrecuperable (dispositivo desconectado...).
    pub failed: AtomicBool,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Shared {
            ring: Mutex::new(VecDeque::with_capacity(1 << 18)),
            space: Condvar::new(),
            consumed_frames: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            channels: 2.into(),
            capacity: (1 << 16).into(),
            failed: AtomicBool::new(false),
        })
    }

    pub fn reset(&self, channels: usize, rate: u32) {
        let mut ring = self.ring.lock();
        ring.clear();
        self.consumed_frames.store(0, Ordering::SeqCst);
        self.channels.store(channels, Ordering::SeqCst);
        // ~300 ms: los cambios de volumen/EQ se oyen rápido y alcanza para el gapless.
        self.capacity.store((rate as usize * 3 / 10).max(4096) * channels, Ordering::SeqCst);
        self.stop.store(false, Ordering::SeqCst);
        self.failed.store(false, Ordering::SeqCst);
    }

    /// Vacía el búfer (búsqueda / cambio de pista). Devuelve los fotogramas consumidos hasta ahora.
    pub fn flush(&self) -> u64 {
        let mut ring = self.ring.lock();
        ring.clear();
        self.space.notify_all();
        self.consumed_frames.load(Ordering::SeqCst)
    }

    pub fn buffered_samples(&self) -> usize {
        self.ring.lock().len()
    }

    /// Escribe muestras; espera hasta `wait_ms` si no hay espacio. Devuelve cuántas escribió.
    pub fn push(&self, samples: &[i32], wait_ms: u64) -> usize {
        let cap = self.capacity.load(Ordering::Relaxed);
        let mut ring = self.ring.lock();
        if ring.len() >= cap {
            self.space.wait_for(&mut ring, std::time::Duration::from_millis(wait_ms));
        }
        let free = cap.saturating_sub(ring.len());
        let ch = self.channels.load(Ordering::Relaxed).max(1);
        let n = (free.min(samples.len()) / ch) * ch;
        ring.extend(&samples[..n]);
        n
    }

    /// Lo llama el backend: llena `out` con fotogramas completos y silencio si falta.
    pub fn pull(&self, out: &mut [i32]) -> usize {
        if self.paused.load(Ordering::Relaxed) {
            out.fill(0);
            return 0;
        }
        let ch = self.channels.load(Ordering::Relaxed).max(1);
        let mut ring = self.ring.lock();
        let n = (ring.len().min(out.len()) / ch) * ch;
        for (dst, src) in out[..n].iter_mut().zip(ring.drain(..n)) {
            *dst = src;
        }
        drop(ring);
        out[n..].fill(0);
        self.consumed_frames.fetch_add((n / ch) as u64, Ordering::SeqCst);
        self.space.notify_all();
        n
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    /// Admite acceso exclusivo/directo (ALSA hw:, WASAPI).
    pub exclusive_capable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    pub rate: u32,
    pub channels: usize,
    pub bits: u32,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpenedInfo {
    pub device_name: String,
    pub rate: u32,
    /// Profundidad entera del DAC si se pudo confirmar (salida exclusiva).
    pub bits: Option<u32>,
    pub exclusive: bool,
    /// El sistema operativo remuestrea (la frecuencia del DAC no es la del archivo).
    pub os_resampling: bool,
}

pub struct OutputHandle {
    pub info: OpenedInfo,
    thread: Option<std::thread::JoinHandle<()>>,
    shared: Arc<Shared>,
}

impl OutputHandle {
    pub fn close(mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub struct OpenRequest {
    pub spec: Spec,
    pub device: Option<String>,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub exclusive: bool,
    /// Pedir la frecuencia del archivo (si no, la nativa del dispositivo).
    pub direct: bool,
}

/// Abre la salida en un hilo dedicado (los objetos de WASAPI/cpal no son `Send`).
pub fn open(req: OpenRequest, shared: Arc<Shared>) -> Result<OutputHandle> {
    let (tx, rx) = crossbeam_channel::bounded::<Result<OpenedInfo>>(1);
    let sh = shared.clone();
    let thread = std::thread::Builder::new()
        .name("bandolier-output".into())
        .spawn(move || backend::run(req, sh, tx))?;
    match rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(Ok(info)) => Ok(OutputHandle { info, thread: Some(thread), shared }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => {
            shared.stop.store(true, Ordering::SeqCst);
            Err(anyhow::anyhow!("el dispositivo no respondió"))
        }
    }
}

pub fn list_devices() -> Vec<DeviceInfo> {
    backend::list_devices()
}

/// Convierte una muestra i32 alineada a la izquierda a bytes little-endian de `bytes` bytes.
#[inline]
#[allow(dead_code)]
pub fn write_sample_le(dst: &mut Vec<u8>, s: i32, container_bytes: usize, valid_bits: u32) {
    match (container_bytes, valid_bits) {
        (2, _) => dst.extend_from_slice(&((s >> 16) as i16).to_le_bytes()),
        (3, _) => {
            let v = s >> 8;
            dst.extend_from_slice(&v.to_le_bytes()[..3]);
        }
        (4, 24) => dst.extend_from_slice(&(s >> 8).to_le_bytes()), // 24 bits en contenedor de 32, justificado a la derecha
        (4, _) => dst.extend_from_slice(&s.to_le_bytes()),
        _ => {}
    }
}

// ---------------------------------------------------------------- Linux / ALSA
#[cfg(target_os = "linux")]
mod backend {
    use super::*;
    use alsa::device_name::HintIter;
    use alsa::pcm::{Access, Format, HwParams, PCM};
    use alsa::{Direction, ValueOr};

    pub fn list_devices() -> Vec<DeviceInfo> {
        let mut out = vec![DeviceInfo {
            id: "default".into(),
            name: "Predeterminado del sistema".into(),
            exclusive_capable: false,
        }];
        let mut seen = std::collections::HashSet::new();
        if let Ok(hints) = HintIter::new_str(None, "pcm") {
            for h in hints {
                let Some(name) = h.name else { continue };
                if h.direction == Some(Direction::Capture) || !name.starts_with("hw:CARD=") {
                    continue;
                }
                if !seen.insert(name.clone()) {
                    continue;
                }
                let desc = h.desc.unwrap_or_default().replace('\n', " · ");
                out.push(DeviceInfo { id: name.clone(), name: if desc.is_empty() { name } else { desc }, exclusive_capable: true });
            }
        }
        out
    }

    fn try_open(dev: &str, spec: Spec, rate: u32, allow_resample: bool) -> Result<(PCM, Format, u32)> {
        let pcm = PCM::new(dev, Direction::Playback, false)?;
        let mut chosen = None;
        // De mayor a menor profundidad: nunca perder bits.
        let formats: &[(Format, u32)] = &[
            (Format::S32LE, 32),
            (Format::S24LE, 24),
            (Format::S243LE, 24),
            (Format::S16LE, 16),
        ];
        for &(fmt, bits) in formats {
            let _ = bits;
            let hwp = HwParams::any(&pcm)?;
            hwp.set_rate_resample(allow_resample)?;
            hwp.set_access(Access::RWInterleaved)?;
            hwp.set_channels(spec.channels as u32)?;
            if hwp.set_format(fmt).is_err() {
                continue;
            }
            hwp.set_rate(rate, ValueOr::Nearest)?;
            let _ = hwp.set_buffer_time_near(250_000, ValueOr::Nearest);
            let _ = hwp.set_period_time_near(50_000, ValueOr::Nearest);
            if pcm.hw_params(&hwp).is_ok() {
                chosen = Some((fmt, bits));
                break;
            }
        }
        let (fmt, _) = chosen.ok_or_else(|| anyhow::anyhow!("el dispositivo no acepta ningún formato PCM entero"))?;
        let actual = pcm.hw_params_current()?.get_rate()?;
        Ok((pcm, fmt, actual))
    }

    pub fn run(req: OpenRequest, sh: Arc<Shared>, tx: crossbeam_channel::Sender<Result<OpenedInfo>>) {
        let card = req.device.clone().filter(|d| d.starts_with("hw:"));
        let rate = if req.direct { req.spec.rate } else { 48_000 };

        // 1) exclusivo: hw: directo, sin remuestreo.  2) plughw: de la misma tarjeta.  3) default.
        let mut attempts: Vec<(String, bool, bool)> = Vec::new();
        if let Some(c) = &card {
            if req.exclusive {
                attempts.push((c.clone(), false, true));
            }
            attempts.push((format!("plug{c}"), true, false));
        }
        attempts.push(("default".into(), true, false));

        let mut opened = None;
        let mut last_err = None;
        for (dev, resample, exclusive) in attempts {
            match try_open(&dev, req.spec, rate, resample) {
                Ok((pcm, fmt, actual)) if !exclusive || actual == rate => {
                    opened = Some((pcm, fmt, actual, exclusive, dev));
                    break;
                }
                Ok(_) => last_err = Some(anyhow::anyhow!("{dev} no admite {rate} Hz")),
                Err(e) => last_err = Some(e),
            }
        }
        let Some((pcm, fmt, actual, exclusive, dev)) = opened else {
            let _ = tx.send(Err(last_err.unwrap_or_else(|| anyhow::anyhow!("sin salida"))));
            return;
        };

        let (container, bits) = match fmt {
            Format::S16LE => (2, 16),
            Format::S243LE => (3, 24),
            Format::S24LE => (4, 24),
            _ => (4, 32),
        };
        let name = list_devices()
            .into_iter()
            .find(|d| Some(&d.id) == card.as_ref())
            .map(|d| d.name.split(" · ").next().unwrap_or(&d.name).to_string())
            .unwrap_or_else(|| if dev == "default" { "Predeterminado".into() } else { dev.clone() });
        let _ = tx.send(Ok(OpenedInfo {
            device_name: name,
            rate: actual,
            // En plug/default ALSA puede convertir: solo confirmamos la profundidad en hw:.
            bits: exclusive.then_some(bits),
            exclusive,
            os_resampling: actual != req.spec.rate,
        }));

        let ch = req.spec.channels;
        let period = 2048usize;
        let mut samples = vec![0i32; period * ch];
        let mut bytes: Vec<u8> = Vec::with_capacity(period * ch * 4);
        let io = pcm.io_bytes();
        while !sh.stop.load(Ordering::Relaxed) {
            sh.pull(&mut samples);
            bytes.clear();
            for &s in &samples {
                write_sample_le(&mut bytes, s, container, bits);
            }
            let mut offset = 0;
            let frame_bytes = container * ch;
            while offset < bytes.len() && !sh.stop.load(Ordering::Relaxed) {
                match io.writei(&bytes[offset..]) {
                    Ok(frames) => offset += frames * frame_bytes,
                    Err(e) => {
                        if pcm.try_recover(e, true).is_err() {
                            sh.failed.store(true, Ordering::SeqCst);
                            return;
                        }
                    }
                }
            }
        }
        let _ = pcm.drop();
    }
}

// ------------------------------------------------------------ Windows / WASAPI
#[cfg(target_os = "windows")]
mod backend {
    use super::*;
    use wasapi::{DeviceCollection, Direction, SampleType, ShareMode, WaveFormat};

    pub fn list_devices() -> Vec<DeviceInfo> {
        let _ = wasapi::initialize_mta();
        let mut out = vec![DeviceInfo {
            id: "default".into(),
            name: "Predeterminado del sistema".into(),
            exclusive_capable: true,
        }];
        if let Ok(coll) = DeviceCollection::new(&Direction::Render) {
            for dev in &coll {
                if let Ok(dev) = dev {
                    if let Ok(name) = dev.get_friendlyname() {
                        out.push(DeviceInfo { id: name.clone(), name, exclusive_capable: true });
                    }
                }
            }
        }
        out
    }

    fn device(id: &Option<String>) -> Result<wasapi::Device, Box<dyn std::error::Error>> {
        match id.as_deref() {
            Some(name) if name != "default" => DeviceCollection::new(&Direction::Render)?.get_device_with_name(name),
            _ => wasapi::get_default_device(&Direction::Render),
        }
    }

    pub fn run(req: OpenRequest, sh: Arc<Shared>, tx: crossbeam_channel::Sender<Result<OpenedInfo>>) {
        let _ = wasapi::initialize_mta();
        let res = (|| -> Result<(), Box<dyn std::error::Error>> {
            let dev = device(&req.device)?;
            let name = dev.get_friendlyname().unwrap_or_else(|_| "Salida".into());
            let ch = req.spec.channels;
            let mut client = dev.get_iaudioclient()?;

            let mut exclusive_fmt: Option<(WaveFormat, usize, u32)> = None;
            if req.exclusive {
                // Entero, de mayor a menor profundidad, a la frecuencia exacta de la pista.
                for (store, valid) in [(32usize, 32usize), (32, 24), (24, 24), (16, 16)] {
                    for mask in [None, Some(0)] {
                        let f = WaveFormat::new(store, valid, &SampleType::Int, req.spec.rate as usize, ch, mask);
                        if let Ok(None) = client.is_supported(&f, &ShareMode::Exclusive) {
                            exclusive_fmt = Some((f, store / 8, valid as u32));
                            break;
                        }
                    }
                    if exclusive_fmt.is_some() {
                        break;
                    }
                }
            }

            let (fmt, container, valid_bits, exclusive, rate, float) = if let Some((f, c, v)) = exclusive_fmt {
                let (def, _min) = client.get_periods()?;
                let period = client.calculate_aligned_period_near(def * 2, Some(128), &f)?;
                client.initialize_client(&f, period, &Direction::Render, &ShareMode::Exclusive, false)?;
                (f, c, v, true, req.spec.rate, false)
            } else {
                // Compartido: float 32; Windows convierte/remuestrea si hace falta.
                let mix = client.get_mixformat()?;
                let mix_rate = mix.get_samplespersec() as u32;
                let rate = if req.direct { req.spec.rate } else { mix_rate };
                let f = WaveFormat::new(32, 32, &SampleType::Float, rate as usize, ch, None);
                let (def, _) = client.get_periods()?;
                client.initialize_client(&f, def * 4, &Direction::Render, &ShareMode::Shared, true)?;
                (f, 4, 32, false, mix_rate, true)
            };
            let _ = fmt;
            let handle = client.set_get_eventhandle()?;
            let render = client.get_audiorenderclient()?;
            let buffer_frames = client.get_bufferframecount()? as usize;

            tx.send(Ok(OpenedInfo {
                device_name: name,
                rate,
                bits: exclusive.then_some(valid_bits),
                exclusive,
                os_resampling: rate != req.spec.rate,
            }))
            .ok();

            let mut samples = vec![0i32; buffer_frames * ch];
            let mut bytes: Vec<u8> = Vec::with_capacity(buffer_frames * ch * 4);
            // Precarga con silencio.
            bytes.resize(buffer_frames * ch * container, 0);
            render.write_to_device(buffer_frames, &bytes, None)?;
            client.start_stream()?;
            while !sh.stop.load(Ordering::Relaxed) {
                if handle.wait_for_event(1000).is_err() {
                    continue;
                }
                let frames = client.get_available_space_in_frames()? as usize;
                if frames == 0 {
                    continue;
                }
                let buf = &mut samples[..frames * ch];
                sh.pull(buf);
                bytes.clear();
                if float {
                    for &s in buf.iter() {
                        bytes.extend_from_slice(&((s as f64 / 2147483648.0) as f32).to_le_bytes());
                    }
                } else {
                    for &s in buf.iter() {
                        write_sample_le(&mut bytes, s, container, valid_bits);
                    }
                }
                render.write_to_device(frames, &bytes, None)?;
            }
            let _ = client.stop_stream();
            Ok(())
        })();
        if let Err(e) = res {
            let msg = e.to_string();
            // Si ya habíamos informado apertura, el error es en marcha.
            if tx.send(Err(anyhow::anyhow!(msg))).is_err() {
                sh.failed.store(true, Ordering::SeqCst);
            }
        }
    }
}

// ------------------------------------------------- macOS (desarrollo) / cpal
#[cfg(target_os = "macos")]
mod backend {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    pub fn list_devices() -> Vec<DeviceInfo> {
        let mut out = vec![DeviceInfo { id: "default".into(), name: "Predeterminado del sistema".into(), exclusive_capable: false }];
        if let Ok(devs) = cpal::default_host().output_devices() {
            for d in devs {
                if let Ok(name) = d.name() {
                    out.push(DeviceInfo { id: name.clone(), name, exclusive_capable: false });
                }
            }
        }
        out
    }

    pub fn run(req: OpenRequest, sh: Arc<Shared>, tx: crossbeam_channel::Sender<Result<OpenedInfo>>) {
        let res = (|| -> Result<(cpal::Stream, OpenedInfo)> {
            let host = cpal::default_host();
            let device = match req.device.as_deref() {
                Some(id) if id != "default" => host
                    .output_devices()?
                    .find(|d| d.name().map(|n| n == id).unwrap_or(false))
                    .or_else(|| host.default_output_device()),
                _ => host.default_output_device(),
            }
            .ok_or_else(|| anyhow::anyhow!("sin dispositivo de salida"))?;
            let name = device.name().unwrap_or_else(|_| "Salida".into());
            let ch = req.spec.channels as u16;
            let wanted = cpal::SampleRate(req.spec.rate);
            let cfg = device
                .supported_output_configs()?
                .find(|c| {
                    req.direct
                        && c.channels() == ch
                        && c.sample_format() == cpal::SampleFormat::F32
                        && c.min_sample_rate() <= wanted
                        && c.max_sample_rate() >= wanted
                })
                .map(|c| c.with_sample_rate(wanted).config());
            let (config, resample) = match cfg {
                Some(c) => (c, false),
                None => {
                    let mut c: cpal::StreamConfig = device.default_output_config()?.config();
                    c.channels = ch;
                    (c, true)
                }
            };
            let out_rate = config.sample_rate.0;
            let step = req.spec.rate as f64 / out_rate as f64;
            let chn = ch as usize;
            let sh2 = sh.clone();
            // Remuestreo lineal de respaldo (solo macOS de desarrollo).
            let mut src: Vec<i32> = Vec::new();
            let mut prev = vec![0i32; chn];
            let mut cur = vec![0i32; chn];
            let mut frac = 1.0f64;
            let stream = device.build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    const S: f32 = 2147483648.0;
                    if !resample {
                        src.resize(data.len(), 0);
                        sh2.pull(&mut src);
                        for (d, s) in data.iter_mut().zip(src.iter()) {
                            *d = *s as f32 / S;
                        }
                        return;
                    }
                    for frame in data.chunks_mut(chn) {
                        while frac >= 1.0 {
                            prev.copy_from_slice(&cur);
                            sh2.pull(&mut cur);
                            frac -= 1.0;
                        }
                        for c in 0..chn {
                            let v = prev[c] as f64 + (cur[c] as f64 - prev[c] as f64) * frac;
                            frame[c] = v as f32 / S;
                        }
                        frac += step;
                    }
                },
                |e| eprintln!("error de salida: {e}"),
                None,
            )?;
            stream.play()?;
            Ok((stream, OpenedInfo { device_name: name, rate: out_rate, bits: None, exclusive: false, os_resampling: resample }))
        })();
        match res {
            Ok((stream, info)) => {
                let _ = tx.send(Ok(info));
                while !sh.stop.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                drop(stream);
            }
            Err(e) => {
                let _ = tx.send(Err(e));
            }
        }
    }
}

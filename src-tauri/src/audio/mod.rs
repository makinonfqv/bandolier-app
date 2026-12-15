//! Motor de reproducción: cola, decodificación en un hilo propio, gapless,
//! DSP y apertura de la salida a la frecuencia de cada pista.

pub mod decoder;
pub mod dsd;
pub mod dsp;
pub mod output;

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

use crate::library::Track;
use crate::settings::{ReplayGainMode, Settings};
use decoder::{Decoder, OpenOpts};
use dsp::Dsp;
use output::{OpenRequest, OpenedInfo, OutputHandle, Shared, Spec};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Default)]
pub struct QueueState {
    pub tracks: Vec<Track>,
    pub original: Vec<Track>,
    pub current: Option<usize>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub version: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone)]
struct Marker {
    at_frame: u64,
    index: usize,
    start_frame: u64,
    rate: u32,
    /// Fuente DSD: Some(true) = DoP, Some(false) = convertida a PCM.
    dsd: Option<bool>,
}

struct EngineStatus {
    state: PlayState,
    markers: VecDeque<Marker>,
    output: Option<OpenedInfo>,
    error: Option<String>,
}

pub enum QueueOp {
    Replace(Vec<Track>, usize),
    Append(Vec<Track>),
    InsertNext(Vec<Track>),
    Remove(usize),
    Clear,
    Jump(usize),
    Shuffle(bool),
    Repeat(RepeatMode),
}

enum Cmd {
    Queue(QueueOp),
    TogglePause,
    SetPaused(bool),
    Stop,
    Seek(f64),
    Next,
    Prev,
    SettingsChanged,
    OutputChanged,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Signal {
    /// idle | bitperfect | direct | processed | resampled
    pub state: &'static str,
    pub reasons: Vec<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub state: PlayState,
    pub index: Option<usize>,
    pub track: Option<Track>,
    pub position: f64,
    pub duration: f64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub queue_len: usize,
    pub queue_version: u64,
    pub output: Option<OpenedInfo>,
    pub signal: Signal,
    pub error: Option<String>,
    /// Radio: lo que está sonando según la emisora.
    pub stream_title: Option<String>,
}

pub struct Player {
    tx: Sender<Cmd>,
    pub queue: Arc<Mutex<QueueState>>,
    shared: Arc<Shared>,
    status: Arc<Mutex<EngineStatus>>,
    settings: Arc<Mutex<Settings>>,
}

impl Player {
    pub fn new(settings: Arc<Mutex<Settings>>) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        let queue = Arc::new(Mutex::new(QueueState::default()));
        let shared = Shared::new();
        let status = Arc::new(Mutex::new(EngineStatus {
            state: PlayState::Stopped,
            markers: VecDeque::new(),
            output: None,
            error: None,
        }));
        let mut engine = Engine {
            rx,
            queue: queue.clone(),
            shared: shared.clone(),
            status: status.clone(),
            settings: settings.clone(),
            dec: None,
            dec_index: 0,
            out: None,
            out_spec: None,
            out_mode: None,
            dsp: Dsp::new(),
            pushed: 0,
            chunk: Vec::new(),
            pending: Vec::new(),
            awaiting_reopen: None,
            tail: Vec::new(),
            eof_after_pending: false,
        };
        std::thread::Builder::new()
            .name("bandolier-engine".into())
            .spawn(move || engine.run())
            .expect("no se pudo iniciar el motor de audio");
        Player { tx, queue, shared, status, settings }
    }

    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    pub fn queue_op(&self, op: QueueOp) {
        self.send(Cmd::Queue(op));
    }
    pub fn toggle_pause(&self) {
        self.send(Cmd::TogglePause);
    }
    pub fn set_paused(&self, p: bool) {
        self.send(Cmd::SetPaused(p));
    }
    pub fn stop(&self) {
        self.send(Cmd::Stop);
    }
    pub fn seek(&self, secs: f64) {
        self.send(Cmd::Seek(secs));
    }
    pub fn next(&self) {
        self.send(Cmd::Next);
    }
    pub fn prev(&self) {
        self.send(Cmd::Prev);
    }
    pub fn settings_changed(&self) {
        self.send(Cmd::SettingsChanged);
    }
    pub fn output_changed(&self) {
        self.send(Cmd::OutputChanged);
    }

    pub fn snapshot(&self) -> Snapshot {
        let consumed = self.shared.consumed_frames.load(Ordering::SeqCst);
        let mut st = self.status.lock();
        while st.markers.len() > 1 && st.markers[1].at_frame <= consumed {
            st.markers.pop_front();
        }
        let (index, position, dsd, src_rate) = match st.markers.front() {
            Some(m) if st.state != PlayState::Stopped => {
                let frames = consumed.saturating_sub(m.at_frame) + m.start_frame;
                (Some(m.index), frames as f64 / m.rate.max(1) as f64, m.dsd, Some(m.rate))
            }
            _ => (None, 0.0, None, None),
        };
        let mut q = self.queue.lock();
        if index.is_some() {
            q.current = index;
        }
        let shown = index.or(q.current);
        let track = shown.and_then(|i| q.tracks.get(i).cloned());
        let settings = self.settings.lock().clone();
        let signal = compute_signal(track.as_ref(), st.output.as_ref(), &settings, st.state, dsd, src_rate);
        let stream_title = track
            .as_ref()
            .filter(|t| t.id.starts_with("radio:"))
            .and_then(|_| crate::net::http::STREAM_TITLE.lock().ok().and_then(|g| g.clone()));
        Snapshot {
            state: st.state,
            index: shown,
            duration: track.as_ref().map(|t| t.duration).unwrap_or(0.0),
            track,
            position,
            shuffle: q.shuffle,
            repeat: q.repeat,
            queue_len: q.tracks.len(),
            queue_version: q.version,
            output: st.output.clone(),
            signal,
            error: st.error.clone(),
            stream_title,
        }
    }
}

fn compute_signal(track: Option<&Track>, out: Option<&OpenedInfo>, s: &Settings, state: PlayState, dsd: Option<bool>, src_rate: Option<u32>) -> Signal {
    let (Some(t), Some(o)) = (track, out) else {
        return Signal { state: "idle", reasons: vec![] };
    };
    if state == PlayState::Stopped {
        return Signal { state: "idle", reasons: vec![] };
    }
    let mut reasons = vec![];
    match dsd {
        // DoP: los bits DSD llegan intactos al DAC.
        Some(true) => return Signal { state: if o.exclusive { "bitperfect" } else { "direct" }, reasons },
        Some(false) => reasons.push("DSD→PCM"),
        None => {}
    }
    let src_rate = src_rate.unwrap_or(t.sample_rate);
    let resampled = o.os_resampling || (dsd.is_none() && o.rate != src_rate);
    if resampled {
        reasons.push("REMUESTREO");
    }
    if s.eq_active() {
        reasons.push("EQ");
    }
    if s.rg_active() && (t.rg_track_gain.is_some() || t.rg_album_gain.is_some()) {
        reasons.push("RG");
    }
    if s.effective_volume() < 0.999 {
        reasons.push("VOL");
    }
    if let (Some(dev_bits), Some(src_bits)) = (o.bits, t.bit_depth) {
        if dev_bits < src_bits {
            reasons.push("PROFUNDIDAD");
        }
    }
    let state = if resampled {
        "resampled"
    } else if !reasons.is_empty() {
        "processed"
    } else if o.bits.is_some() && o.exclusive {
        "bitperfect"
    } else {
        "direct"
    };
    Signal { state, reasons }
}

struct Engine {
    rx: Receiver<Cmd>,
    queue: Arc<Mutex<QueueState>>,
    shared: Arc<Shared>,
    status: Arc<Mutex<EngineStatus>>,
    settings: Arc<Mutex<Settings>>,
    dec: Option<Decoder>,
    dec_index: usize,
    out: Option<OutputHandle>,
    out_spec: Option<Spec>,
    out_mode: Option<(Option<String>, bool, bool)>,
    dsp: Dsp,
    pushed: u64,
    chunk: Vec<i32>,
    pending: Vec<i32>,
    /// La pista siguiente tiene otro formato: se abre cuando termine de sonar la actual.
    awaiting_reopen: Option<(usize, Decoder)>,
    /// Fundido cruzado: últimos segundos ya procesados de la pista que se decodifica,
    /// retenidos para mezclarlos con el comienzo de la siguiente.
    tail: Vec<i32>,
    /// La pista terminó y su cola se está enviando sin fundido.
    eof_after_pending: bool,
}

fn dsd_flag(dec: &Decoder) -> Option<bool> {
    if dec.dop { Some(true) } else if dec.dsd_pcm { Some(false) } else { None }
}

/// Fundido de igual potencia: `a` baja con coseno y `b` sube con seno.
pub fn mix_equal_power(a: &[i32], b: &[i32], ch: usize) -> Vec<i32> {
    let frames = a.len() / ch.max(1);
    let mut out = Vec::with_capacity(a.len());
    for f in 0..frames {
        let t = (f as f64 + 0.5) / frames as f64 * std::f64::consts::FRAC_PI_2;
        let (ga, gb) = (t.cos(), t.sin());
        for c in 0..ch {
            let i = f * ch + c;
            let v = a[i] as f64 * ga + b.get(i).copied().unwrap_or(0) as f64 * gb;
            out.push(v.clamp(i32::MIN as f64, i32::MAX as f64) as i32);
        }
    }
    out
}

fn out_channels(src: usize) -> usize {
    src.max(2)
}

impl Engine {
    fn run(&mut self) {
        loop {
            let busy = self.dec.is_some() || !self.pending.is_empty() || !self.tail.is_empty() || self.awaiting_reopen.is_some();
            let paused = self.status.lock().state == PlayState::Paused;
            let cmd = if busy && !paused {
                match self.rx.try_recv() {
                    Ok(c) => Some(c),
                    Err(crossbeam_channel::TryRecvError::Empty) => None,
                    Err(_) => return,
                }
            } else {
                match self.rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(c) => Some(c),
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => None,
                    Err(_) => return,
                }
            };
            if let Some(c) = cmd {
                self.handle(c);
                continue;
            }

            if self.out.is_some() && self.shared.failed.load(Ordering::SeqCst) {
                self.fail("Se perdió el dispositivo de salida".into());
                continue;
            }

            // Fin de la cola: esperar a que suene lo que queda y liberar el DAC.
            if !busy && self.out.is_some() && !paused {
                if self.shared.buffered_samples() == 0 {
                    std::thread::sleep(Duration::from_millis(150));
                    self.close_output();
                    self.status.lock().state = PlayState::Stopped;
                }
                continue;
            }

            if !self.pending.is_empty() {
                let n = self.shared.push(&self.pending, 20);
                if n > 0 {
                    let ch = self.out_spec.map(|s| s.channels).unwrap_or(2);
                    self.pushed += (n / ch) as u64;
                    self.pending.drain(..n);
                }
                continue;
            }

            if self.eof_after_pending {
                self.eof_after_pending = false;
                self.on_track_end();
                continue;
            }

            if self.awaiting_reopen.is_some() {
                if self.shared.buffered_samples() == 0 {
                    let (idx, dec) = self.awaiting_reopen.take().unwrap();
                    self.begin(idx, dec, 0, true);
                } else {
                    std::thread::sleep(Duration::from_millis(5));
                }
                continue;
            }

            if let Some(dec) = self.dec.as_mut() {
                match dec.next_chunk(&mut self.chunk) {
                    Ok(true) => {
                        let src_ch = dec.channels;
                        let mut data = std::mem::take(&mut self.chunk);
                        if src_ch == 1 {
                            data = data.iter().flat_map(|s| [*s, *s]).collect();
                        }
                        if !dec.dop {
                            self.dsp.process(&mut data);
                        }
                        let hold = self.crossfade_hold();
                        if hold == 0 && self.tail.is_empty() {
                            self.pending = data;
                        } else {
                            self.tail.extend_from_slice(&data);
                            self.chunk = data;
                            let excess = self.tail.len().saturating_sub(hold);
                            self.pending = self.tail.drain(..excess).collect();
                        }
                    }
                    Ok(false) => self.finish_track(),
                    Err(e) => {
                        eprintln!("error de decodificación: {e}");
                        self.finish_track();
                    }
                }
            }
        }
    }

    /// Muestras que se retienen al final de la pista actual para el fundido (0 = sin fundido).
    fn crossfade_hold(&self) -> usize {
        let Some(dec) = self.dec.as_ref() else { return 0 };
        let (on, secs) = {
            let s = self.settings.lock();
            (s.crossfade && !s.bit_perfect && !dec.dop, s.crossfade_secs.clamp(1.0, 12.0) as f64)
        };
        if !on || self.track_at(self.dec_index).map(|t| t.id.starts_with("radio:")).unwrap_or(true) {
            return 0;
        }
        (secs * dec.rate as f64) as usize * out_channels(dec.channels)
    }

    /// Fin del archivo: mezcla con la siguiente si corresponde; si no, suena lo retenido y sigue sin pausa.
    fn finish_track(&mut self) {
        let tail = std::mem::take(&mut self.tail);
        if tail.is_empty() {
            self.on_track_end();
            return;
        }
        match self.try_crossfade(&tail) {
            Some(mixed) => self.pending = mixed,
            None => {
                self.pending = tail;
                self.eof_after_pending = true;
            }
        }
    }

    /// Abre la siguiente pista y la mezcla con `tail` con curvas de igual potencia.
    /// No se funde si cambia la frecuencia o los canales (se toca sin pausa), entre
    /// pistas del mismo álbum (si así se eligió), con DoP, ni al repetir una pista.
    fn try_crossfade(&mut self, tail: &[i32]) -> Option<Vec<i32>> {
        let skip_album = self.settings.lock().crossfade_skip_album;
        let next = self.next_index(self.dec_index, false)?;
        if next == self.dec_index {
            return None;
        }
        let cur = self.track_at(self.dec_index)?;
        let nt = self.track_at(next)?;
        if nt.id.starts_with("radio:") {
            return None;
        }
        if skip_album && !cur.album.is_empty() && cur.album == nt.album && cur.album_artist == nt.album_artist {
            return None;
        }
        let spec = self.out_spec?;
        if self.out_mode.as_ref() != Some(&self.current_mode()) {
            return None;
        }
        let mut dec = self.open_dec(&nt, false).ok()?;
        if dec.rate != spec.rate || out_channels(dec.channels) != spec.channels || dec.dop {
            return None;
        }
        self.configure_dsp(next, dec.rate, dec.channels);
        let mut buf: Vec<i32> = Vec::with_capacity(tail.len() + 16384);
        let mut chunk = Vec::new();
        while buf.len() < tail.len() {
            match dec.next_chunk(&mut chunk) {
                Ok(true) => {
                    let mut data = std::mem::take(&mut chunk);
                    if dec.channels == 1 {
                        data = data.iter().flat_map(|s| [*s, *s]).collect();
                    }
                    self.dsp.process(&mut data);
                    buf.extend_from_slice(&data);
                    chunk = data;
                }
                _ => break,
            }
        }
        let out = mix_equal_power(tail, &buf, spec.channels);
        // Lo que sobró de la siguiente pista pasa a su propia retención.
        if buf.len() > out.len() {
            self.tail = buf.split_off(out.len());
        }
        self.status.lock().markers.push_back(Marker { at_frame: self.pushed, index: next, start_frame: 0, rate: dec.rate, dsd: None });
        self.dec_index = next;
        self.dec = Some(dec);
        Some(out)
    }

    fn fail(&mut self, msg: String) {
        self.dec = None;
        self.pending.clear();
        self.tail.clear();
        self.eof_after_pending = false;
        self.awaiting_reopen = None;
        self.close_output();
        let mut st = self.status.lock();
        st.state = PlayState::Stopped;
        st.error = Some(msg);
    }

    fn close_output(&mut self) {
        if let Some(o) = self.out.take() {
            o.close();
        }
        self.out_spec = None;
        self.out_mode = None;
        self.status.lock().output = None;
    }

    fn current_mode(&self) -> (Option<String>, bool, bool) {
        let s = self.settings.lock();
        (s.device.clone(), s.wants_exclusive(), s.wants_direct())
    }

    /// DoP solo con salida exclusiva y si nada va a tocar la señal (EQ o volumen la destruirían).
    fn dop_allowed(&self) -> bool {
        let s = self.settings.lock();
        s.dsd_dop && s.wants_exclusive() && !s.eq_active() && s.effective_volume() >= 0.999
    }

    fn open_dec(&self, track: &Track, allow_dop: bool) -> anyhow::Result<Decoder> {
        let opts = OpenOpts { allow_dop: allow_dop && self.dop_allowed(), live: track.id.starts_with("radio:") };
        Decoder::open_range(Path::new(&track.path), track.start, track.end, opts)
    }

    fn track_at(&self, i: usize) -> Option<Track> {
        self.queue.lock().tracks.get(i).cloned()
    }

    fn play_index(&self) -> Option<usize> {
        let consumed = self.shared.consumed_frames.load(Ordering::SeqCst);
        let st = self.status.lock();
        st.markers.iter().rev().find(|m| m.at_frame <= consumed).or(st.markers.front()).map(|m| m.index)
    }

    fn play_position(&self) -> f64 {
        let consumed = self.shared.consumed_frames.load(Ordering::SeqCst);
        let st = self.status.lock();
        st.markers
            .iter()
            .rev()
            .find(|m| m.at_frame <= consumed)
            .map(|m| (consumed.saturating_sub(m.at_frame) + m.start_frame) as f64 / m.rate.max(1) as f64)
            .unwrap_or(0.0)
    }

    fn configure_dsp(&mut self, idx: usize, rate: u32, channels: usize) {
        let t = self.track_at(idx);
        let s = self.settings.lock().clone();
        let (gain, peak) = match (s.replay_gain, t) {
            (ReplayGainMode::Track, Some(t)) => (t.rg_track_gain.or(t.rg_album_gain), t.rg_track_peak.or(t.rg_album_peak)),
            (ReplayGainMode::Album, Some(t)) => (t.rg_album_gain.or(t.rg_track_gain), t.rg_album_peak.or(t.rg_track_peak)),
            _ => (None, None),
        };
        self.dsp.configure(&s, rate, out_channels(channels), gain, peak);
    }

    /// Abre la pista `idx` desde `start` segundos y la hace sonar de inmediato.
    fn start_track(&mut self, idx: usize, start: f64) {
        let len = self.queue.lock().tracks.len();
        // Si un archivo no abre, prueba con los siguientes.
        for step in 0..len.max(1) {
            let i = (idx + step) % len.max(1);
            let Some(track) = self.track_at(i) else { break };
            match self.open_dec(&track, true) {
                Ok(mut dec) => {
                    let start_frame = if start > 0.5 { dec.seek(start).unwrap_or(0) } else { 0 };
                    self.begin(i, dec, start_frame, false);
                    return;
                }
                Err(e) => {
                    eprintln!("no se pudo abrir {}: {e}", track.path);
                    if step + 1 == len {
                        self.fail(format!("No se pudo abrir «{}»", track.title));
                    }
                }
            }
        }
    }

    /// Hace sonar `dec` como pista `idx`. Reutiliza la salida si el formato no cambió.
    fn begin(&mut self, idx: usize, dec: Decoder, start_frame: u64, after_drain: bool) {
        let spec = Spec { rate: dec.rate, channels: out_channels(dec.channels), bits: dec.bits };
        let mode = self.current_mode();
        self.pending.clear();
        self.tail.clear();
        self.eof_after_pending = false;
        self.awaiting_reopen = None;
        let reuse = self.out.is_some()
            && self.out_spec.map(|s| s.rate == spec.rate && s.channels == spec.channels).unwrap_or(false)
            && self.out_mode.as_ref() == Some(&mode);
        let at_frame;
        if reuse {
            at_frame = self.shared.flush();
            self.pushed = at_frame;
        } else {
            self.close_output();
            self.shared.reset(spec.channels, spec.rate);
            let req = OpenRequest { spec, device: mode.0.clone(), exclusive: mode.1, direct: mode.2 };
            match output::open(req, self.shared.clone()) {
                Ok(h) if dec.dop && (!h.info.exclusive || h.info.os_resampling || h.info.rate != spec.rate) => {
                    // El DAC no quedó en exclusivo a la frecuencia DoP: convertir a PCM.
                    h.close();
                    self.out = None;
                    self.out_spec = None;
                    self.out_mode = None;
                    let secs = start_frame as f64 / spec.rate.max(1) as f64;
                    let Some(track) = self.track_at(idx) else { return };
                    match self.open_dec(&track, false) {
                        Ok(mut d) => {
                            let sf = if secs > 0.5 { d.seek(secs).unwrap_or(0) } else { 0 };
                            self.begin(idx, d, sf, after_drain);
                        }
                        Err(e) => self.fail(format!("No se pudo abrir «{}»: {e}", track.title)),
                    }
                    return;
                }
                Ok(h) => {
                    self.status.lock().output = Some(h.info.clone());
                    self.out = Some(h);
                    self.out_spec = Some(spec);
                    self.out_mode = Some(mode);
                }
                Err(e) => {
                    self.fail(format!("No se pudo abrir la salida: {e}"));
                    return;
                }
            }
            at_frame = 0;
            self.pushed = 0;
        }
        self.configure_dsp(idx, spec.rate, dec.channels);
        let dsd = dsd_flag(&dec);
        self.dec_index = idx;
        self.dec = Some(dec);
        let mut st = self.status.lock();
        st.markers.clear();
        st.markers.push_back(Marker { at_frame, index: idx, start_frame, rate: spec.rate, dsd });
        st.error = None;
        if st.state == PlayState::Stopped || !after_drain {
            st.state = if st.state == PlayState::Paused { PlayState::Paused } else { PlayState::Playing };
        }
        self.shared.paused.store(st.state == PlayState::Paused, Ordering::SeqCst);
        drop(st);
        self.queue.lock().current = Some(idx);
    }

    fn next_index(&self, from: usize, manual: bool) -> Option<usize> {
        let q = self.queue.lock();
        let len = q.tracks.len();
        if len == 0 {
            return None;
        }
        match q.repeat {
            RepeatMode::One if !manual => Some(from.min(len - 1)),
            RepeatMode::All | RepeatMode::One => Some((from + 1) % len),
            RepeatMode::Off => (from + 1 < len).then_some(from + 1),
        }
    }

    /// Fin del archivo en decodificación: encadena la siguiente sin silencio si comparte formato.
    fn on_track_end(&mut self) {
        let was_dop = self.dec.as_ref().map(|d| d.dop).unwrap_or(false);
        self.dec = None;
        let mut from = self.dec_index;
        let len = self.queue.lock().tracks.len();
        for _ in 0..len {
            let Some(next) = self.next_index(from, false) else { return };
            let Some(track) = self.track_at(next) else { return };
            let dec = match self.open_dec(&track, true) {
                Ok(d) => d,
                Err(e) => {
                    // Pista ilegible: se salta.
                    eprintln!("no se pudo abrir {}: {e}", track.path);
                    if next == from {
                        return;
                    }
                    from = next;
                    continue;
                }
            };
            let same = self
                .out_spec
                .map(|s| s.rate == dec.rate && s.channels == out_channels(dec.channels))
                .unwrap_or(false)
                && self.out_mode.as_ref() == Some(&self.current_mode())
                && dec.dop == was_dop;
            if same {
                // Gapless: mismo búfer, solo se marca dónde empieza la nueva pista.
                self.configure_dsp(next, dec.rate, dec.channels);
                self.status.lock().markers.push_back(Marker { at_frame: self.pushed, index: next, start_frame: 0, rate: dec.rate, dsd: dsd_flag(&dec) });
                self.dec_index = next;
                self.dec = Some(dec);
            } else {
                self.awaiting_reopen = Some((next, dec));
            }
            return;
        }
    }

    /// La cola cambió de orden o de contenido. Si la pista siguiente ya estaba
    /// precargada, se vuelve a cargar la actual desde su posición.
    fn resync(&mut self, new_current: Option<usize>) {
        let prebuffered = self.dec_index != self.play_index().unwrap_or(self.dec_index) || self.awaiting_reopen.is_some();
        match new_current {
            None => self.handle(Cmd::Stop),
            Some(j) if prebuffered => {
                let pos = self.play_position();
                if self.out.is_some() {
                    self.start_track(j, pos);
                }
            }
            Some(j) => {
                self.dec_index = j;
                let mut st = self.status.lock();
                for m in st.markers.iter_mut() {
                    m.index = j;
                }
                drop(st);
                self.queue.lock().current = Some(j);
            }
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Queue(op) => self.queue_op(op),
            Cmd::TogglePause => {
                let paused = self.status.lock().state == PlayState::Paused;
                self.handle(Cmd::SetPaused(!paused));
            }
            Cmd::SetPaused(p) => {
                let state = self.status.lock().state;
                match (state, p) {
                    (PlayState::Playing, true) => {
                        self.status.lock().state = PlayState::Paused;
                        self.shared.paused.store(true, Ordering::SeqCst);
                    }
                    (PlayState::Paused, false) => {
                        self.status.lock().state = PlayState::Playing;
                        self.shared.paused.store(false, Ordering::SeqCst);
                    }
                    (PlayState::Stopped, false) => {
                        let cur = self.queue.lock().current.or(Some(0));
                        if let Some(i) = cur {
                            if self.track_at(i).is_some() {
                                self.start_track(i, 0.0);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Cmd::Stop => {
                self.dec = None;
                self.pending.clear();
        self.tail.clear();
        self.eof_after_pending = false;
                self.awaiting_reopen = None;
                self.close_output();
                let mut st = self.status.lock();
                st.state = PlayState::Stopped;
                st.markers.clear();
            }
            Cmd::Seek(secs) => {
                if let Some(i) = self.play_index() {
                    if self.status.lock().state != PlayState::Stopped {
                        self.start_track(i, secs);
                    }
                }
            }
            Cmd::Next => {
                let cur = self.play_index().or(self.queue.lock().current);
                if let Some(n) = cur.and_then(|c| self.next_index(c, true)) {
                    self.start_track(n, 0.0);
                } else {
                    self.handle(Cmd::Stop);
                }
            }
            Cmd::Prev => {
                let cur = self.play_index().or(self.queue.lock().current).unwrap_or(0);
                if self.play_position() > 3.0 {
                    self.start_track(cur, 0.0);
                } else {
                    let (len, repeat) = {
                        let q = self.queue.lock();
                        (q.tracks.len(), q.repeat)
                    };
                    if len == 0 {
                        return;
                    }
                    let p = if cur == 0 { if repeat == RepeatMode::Off { 0 } else { len - 1 } } else { cur - 1 };
                    self.start_track(p, 0.0);
                }
            }
            Cmd::SettingsChanged => {
                // Un DSD que debe cambiar entre DoP y PCM se vuelve a abrir en la misma posición.
                let dsd_switch = self.dec.as_ref().map(|d| (d.dop || d.dsd_pcm) && d.dop != self.dop_allowed()).unwrap_or(false);
                if dsd_switch && self.status.lock().state != PlayState::Stopped {
                    if let Some(i) = self.play_index() {
                        let pos = self.play_position();
                        self.start_track(i, pos);
                        return;
                    }
                }
                if self.dec.is_some() {
                    let (rate, ch) = {
                        let d = self.dec.as_ref().unwrap();
                        (d.rate, d.channels)
                    };
                    self.configure_dsp(self.dec_index, rate, ch);
                }
            }
            Cmd::OutputChanged => {
                let state = self.status.lock().state;
                if state != PlayState::Stopped {
                    if let Some(i) = self.play_index() {
                        let pos = self.play_position();
                        self.close_output();
                        self.start_track(i, pos);
                    }
                }
            }
        }
    }

    fn queue_op(&mut self, op: QueueOp) {
        let playing = self.status.lock().state != PlayState::Stopped;
        let cur = if playing { self.play_index() } else { self.queue.lock().current };
        match op {
            QueueOp::Replace(tracks, index) => {
                {
                    let mut q = self.queue.lock();
                    q.original = tracks.clone();
                    q.tracks = tracks;
                    q.version += 1;
                    let mut index = index.min(q.tracks.len().saturating_sub(1));
                    if q.shuffle && !q.tracks.is_empty() {
                        // La elegida suena primero; el resto se baraja.
                        let chosen = q.tracks.remove(index);
                        q.tracks.shuffle(&mut rand::thread_rng());
                        q.tracks.insert(0, chosen);
                        index = 0;
                    }
                    q.current = Some(index);
                }
                let idx = self.queue.lock().current.unwrap_or(0);
                if self.status.lock().state == PlayState::Paused {
                    self.status.lock().state = PlayState::Playing;
                    self.shared.paused.store(false, Ordering::SeqCst);
                }
                self.start_track(idx, 0.0);
            }
            QueueOp::Append(tracks) => {
                let mut q = self.queue.lock();
                q.original.extend(tracks.iter().cloned());
                q.tracks.extend(tracks);
                q.version += 1;
            }
            QueueOp::InsertNext(tracks) => {
                {
                    let mut q = self.queue.lock();
                    let at = cur.map(|c| c + 1).unwrap_or(0).min(q.tracks.len());
                    for (k, t) in tracks.iter().enumerate() {
                        q.tracks.insert(at + k, t.clone());
                    }
                    let oat = cur
                        .and_then(|c| q.tracks.get(c).map(|t| t.id.clone()))
                        .and_then(|id| q.original.iter().position(|t| t.id == id))
                        .map(|p| p + 1)
                        .unwrap_or(q.original.len());
                    for (k, t) in tracks.into_iter().enumerate() {
                        q.original.insert(oat + k, t);
                    }
                    q.version += 1;
                }
                if playing {
                    self.resync(cur);
                }
            }
            QueueOp::Remove(i) => {
                let removed_current = cur == Some(i);
                let new_cur = {
                    let mut q = self.queue.lock();
                    if i >= q.tracks.len() {
                        return;
                    }
                    let t = q.tracks.remove(i);
                    if let Some(p) = q.original.iter().position(|o| o.id == t.id) {
                        q.original.remove(p);
                    }
                    q.version += 1;
                    match cur {
                        Some(c) if c > i => Some(c - 1),
                        Some(c) if c == i => (c < q.tracks.len()).then_some(c),
                        other => other,
                    }
                };
                if removed_current && playing {
                    match new_cur {
                        Some(j) => self.start_track(j, 0.0),
                        None => self.handle(Cmd::Stop),
                    }
                } else if playing {
                    self.resync(new_cur);
                } else {
                    self.queue.lock().current = new_cur;
                }
            }
            QueueOp::Clear => {
                self.handle(Cmd::Stop);
                let mut q = self.queue.lock();
                q.tracks.clear();
                q.original.clear();
                q.current = None;
                q.version += 1;
            }
            QueueOp::Jump(i) => {
                if self.track_at(i).is_some() {
                    if self.status.lock().state == PlayState::Paused {
                        self.status.lock().state = PlayState::Playing;
                    }
                    self.start_track(i, 0.0);
                }
            }
            QueueOp::Shuffle(on) => {
                let new_cur = {
                    let mut q = self.queue.lock();
                    if q.shuffle == on {
                        return;
                    }
                    q.shuffle = on;
                    q.version += 1;
                    let cur_id = cur.and_then(|c| q.tracks.get(c)).map(|t| t.id.clone());
                    if on {
                        let start = cur.map(|c| c + 1).unwrap_or(0).min(q.tracks.len());
                        q.tracks[start..].shuffle(&mut rand::thread_rng());
                        cur
                    } else {
                        q.tracks = q.original.clone();
                        cur_id.and_then(|id| q.tracks.iter().position(|t| t.id == id))
                    }
                };
                if playing {
                    self.resync(new_cur);
                } else {
                    self.queue.lock().current = new_cur;
                }
            }
            QueueOp::Repeat(mode) => {
                let mut q = self.queue.lock();
                q.repeat = mode;
                q.version += 1;
            }
        }
    }
}

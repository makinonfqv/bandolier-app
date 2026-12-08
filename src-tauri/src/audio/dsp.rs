//! Procesamiento digital: ecualizador de 10 bandas (biquads RBJ en f64),
//! preamplificador, ReplayGain y volumen. Si nada está activo la señal no se toca.

use crate::settings::Settings;

pub const EQ_FREQS: [f64; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
const EQ_Q: f64 = 1.41;

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Biquad {
    fn peaking(freq: f64, gain_db: f64, rate: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * (freq / rate);
        let alpha = w0.sin() / (2.0 * EQ_Q);
        let cos = w0.cos();
        let a0 = 1.0 + alpha / a;
        Biquad {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    z1: f64,
    z2: f64,
}

pub struct Dsp {
    rate: u32,
    channels: usize,
    filters: Vec<Biquad>,
    states: Vec<Vec<State>>, // [canal][banda]
    eq_on: bool,
    gain: f64,
    pub active: bool,
}

impl Dsp {
    pub fn new() -> Self {
        Dsp { rate: 0, channels: 0, filters: vec![], states: vec![], eq_on: false, gain: 1.0, active: false }
    }

    /// Reconfigura según ajustes, formato y ganancia ReplayGain (en dB) de la pista.
    pub fn configure(&mut self, s: &Settings, rate: u32, channels: usize, rg_db: Option<f32>, rg_peak: Option<f32>) {
        let format_changed = rate != self.rate || channels != self.channels;
        self.rate = rate;
        self.channels = channels;
        self.eq_on = s.eq_active() && (s.eq_gains.iter().any(|g| g.abs() > 0.01) || s.preamp.abs() > 0.01);

        let mut gain = s.effective_volume() as f64;
        if s.rg_active() {
            if let Some(db) = rg_db {
                let mut g = 10f64.powf(db as f64 / 20.0);
                // Evita recortar si la etiqueta trae el pico.
                if let Some(peak) = rg_peak.filter(|p| *p > 0.0) {
                    g = g.min(1.0 / peak as f64);
                }
                gain *= g;
            }
        }
        if self.eq_on {
            gain *= 10f64.powf(s.preamp as f64 / 20.0);
            self.filters = EQ_FREQS
                .iter()
                .zip(s.eq_gains.iter())
                .filter(|(f, g)| g.abs() > 0.01 && **f < rate as f64 / 2.0)
                .map(|(f, g)| Biquad::peaking(*f, *g as f64, rate as f64))
                .collect();
        } else {
            self.filters.clear();
        }
        if format_changed || self.states.len() != channels || self.states.first().map(|v| v.len()) != Some(self.filters.len()) {
            self.states = vec![vec![State::default(); self.filters.len()]; channels];
        }
        self.gain = gain;
        self.active = self.eq_on || (gain - 1.0).abs() > 1e-9;
    }

    /// Procesa en sitio muestras i32 alineadas a la izquierda.
    pub fn process(&mut self, samples: &mut [i32]) {
        if !self.active || self.channels == 0 {
            return;
        }
        const SCALE: f64 = 2147483648.0;
        let ch = self.channels;
        for (i, s) in samples.iter_mut().enumerate() {
            let c = i % ch;
            let mut x = *s as f64 / SCALE;
            for (f, st) in self.filters.iter().zip(self.states[c].iter_mut()) {
                // Forma directa II transpuesta.
                let y = f.b0 * x + st.z1;
                st.z1 = f.b1 * x - f.a1 * y + st.z2;
                st.z2 = f.b2 * x - f.a2 * y;
                x = y;
            }
            x *= self.gain;
            *s = (x * SCALE).round().clamp(i32::MIN as f64, i32::MAX as f64) as i32;
        }
    }
}

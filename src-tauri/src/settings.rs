//! Ajustes persistentes (JSON en la carpeta de datos de la app).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ReplayGainMode {
    #[default]
    Off,
    Track,
    Album,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// 0.0 – 1.0. Por debajo de 1.0 la señal se procesa digitalmente.
    pub volume: f32,
    pub eq_enabled: bool,
    pub eq_gains: [f32; 10],
    pub preamp: f32,
    pub eq_preset: String,
    pub replay_gain: ReplayGainMode,
    /// Desactiva EQ/RG/volumen, abre el DAC en modo exclusivo a la
    /// frecuencia y profundidad de cada pista.
    pub bit_perfect: bool,
    /// Cambia la frecuencia del DAC a la de cada archivo (sin remuestreo).
    pub direct_output: bool,
    /// ALSA `hw:` en Linux, WASAPI exclusivo en Windows.
    pub exclusive: bool,
    /// Identificador del dispositivo; `None` = predeterminado del sistema.
    pub device: Option<String>,
    /// DSD como DoP cuando la salida es exclusiva (si no, se convierte a PCM).
    pub dsd_dop: bool,
    /// Fundido cruzado entre pistas (no aplica en bit-perfect, DoP ni radio).
    pub crossfade: bool,
    /// Duración del fundido, 1–12 s.
    pub crossfade_secs: f32,
    /// No fundir pistas consecutivas del mismo álbum (se tocan sin pausa).
    pub crossfade_skip_album: bool,
    /// Versión de ID3v2 para MP3/WAV/AIFF/DSD que no tienen etiqueta: "2.3" o "2.4".
    pub id3_default: String,
    /// Preferencias de la interfaz (pestaña, orden, vista...).
    pub ui: serde_json::Value,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 1.0,
            eq_enabled: false,
            eq_gains: [0.0; 10],
            preamp: 0.0,
            eq_preset: "Plano".into(),
            replay_gain: ReplayGainMode::Off,
            bit_perfect: false,
            direct_output: true,
            exclusive: false,
            device: None,
            dsd_dop: true,
            crossfade: false,
            crossfade_secs: 4.0,
            crossfade_skip_album: true,
            id3_default: "2.3".into(),
            ui: serde_json::json!({}),
        }
    }
}

impl Settings {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        fs::read(Self::path(data_dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) {
        let _ = fs::create_dir_all(data_dir);
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = fs::write(Self::path(data_dir), json);
        }
    }

    pub fn eq_active(&self) -> bool {
        self.eq_enabled && !self.bit_perfect
    }
    pub fn rg_active(&self) -> bool {
        self.replay_gain != ReplayGainMode::Off && !self.bit_perfect
    }
    pub fn effective_volume(&self) -> f32 {
        if self.bit_perfect { 1.0 } else { self.volume.clamp(0.0, 1.0) }
    }
    pub fn wants_exclusive(&self) -> bool {
        self.exclusive || self.bit_perfect
    }
    pub fn wants_direct(&self) -> bool {
        self.direct_output || self.bit_perfect
    }
}

//! Controles multimedia del sistema: MPRIS en Linux (teclas multimedia,
//! applet de sonido de GNOME/KDE, auriculares Bluetooth) y SMTC en Windows
//! (teclas multimedia, panel de volumen, pantalla de bloqueo).

use tauri::AppHandle;

#[cfg(any(target_os = "linux", target_os = "windows"))]
mod imp {
    use std::time::Duration;

    use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
    use tauri::{AppHandle, Manager};

    use crate::audio::PlayState;
    use crate::AppState;

    fn handle(app: &AppHandle, ev: MediaControlEvent) {
        let state = app.state::<AppState>();
        let p = &state.player;
        match ev {
            MediaControlEvent::Play => p.set_paused(false),
            MediaControlEvent::Pause => p.set_paused(true),
            MediaControlEvent::Toggle => p.toggle_pause(),
            MediaControlEvent::Next => p.next(),
            MediaControlEvent::Previous => p.prev(),
            MediaControlEvent::Stop => p.stop(),
            MediaControlEvent::Seek(dir) | MediaControlEvent::SeekBy(dir, _) => {
                let step = match ev {
                    MediaControlEvent::SeekBy(_, d) => d.as_secs_f64(),
                    _ => 10.0,
                };
                let pos = p.snapshot().position;
                p.seek(match dir {
                    SeekDirection::Forward => pos + step,
                    SeekDirection::Backward => (pos - step).max(0.0),
                });
            }
            MediaControlEvent::SetPosition(MediaPosition(d)) => p.seek(d.as_secs_f64()),
            MediaControlEvent::Raise => {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.unminimize();
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            MediaControlEvent::Quit => app.exit(0),
            _ => {}
        }
    }

    fn cover_url(app: &AppHandle, key: &str) -> Option<String> {
        let path = app.state::<AppState>().library.lock().cover_dir.join(format!("{key}.jpg"));
        if !path.exists() {
            return None;
        }
        let s = path.to_string_lossy().to_string();
        // Linux: file:///ruta; Windows: souvlaki quita "file://" y abre la ruta tal cual.
        Some(format!("file://{s}"))
    }

    pub fn start(app: &AppHandle) {
        #[cfg(target_os = "windows")]
        let hwnd = match app.get_webview_window("main").and_then(|w| w.hwnd().ok()) {
            Some(h) => Some(h.0 as *mut std::ffi::c_void),
            None => return,
        };
        #[cfg(not(target_os = "windows"))]
        let hwnd = None;

        let config = PlatformConfig { display_name: "Bandolier HIFI Player", dbus_name: "bandolier", hwnd };
        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("controles multimedia no disponibles: {e:?}");
                return;
            }
        };
        let h = app.clone();
        if let Err(e) = controls.attach(move |ev| handle(&h, ev)) {
            eprintln!("controles multimedia no disponibles: {e:?}");
            return;
        }
        let app = app.clone();
        let _ = std::thread::Builder::new().name("bandolier-media".into()).spawn(move || {
            // Se avisa al cambiar de pista o de estado, o si la posición salta
            // (el sistema la extrapola mientras suena).
            let mut last_track: Option<String> = None;
            let mut last_state: Option<PlayState> = None;
            let mut reported = (0.0f64, std::time::Instant::now());
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let snap = app.state::<AppState>().player.snapshot();
                let id = snap.track.as_ref().map(|t| t.id.clone());
                if id != last_track {
                    if let Some(t) = &snap.track {
                        let cover = t.cover.as_deref().and_then(|k| cover_url(&app, k));
                        let _ = controls.set_metadata(MediaMetadata {
                            title: Some(&t.title),
                            album: Some(&t.album),
                            artist: Some(&t.artist),
                            cover_url: cover.as_deref(),
                            duration: Some(Duration::from_secs_f64(t.duration.max(0.0))),
                        });
                    }
                    last_track = id;
                    last_state = None;
                }
                let expected = reported.0 + if snap.state == PlayState::Playing { reported.1.elapsed().as_secs_f64() } else { 0.0 };
                let jumped = (snap.position - expected).abs() > 1.5;
                if Some(snap.state) != last_state || jumped {
                    let progress = Some(MediaPosition(Duration::from_secs_f64(snap.position.max(0.0))));
                    let pb = match snap.state {
                        PlayState::Playing => MediaPlayback::Playing { progress },
                        PlayState::Paused => MediaPlayback::Paused { progress },
                        PlayState::Stopped => MediaPlayback::Stopped,
                    };
                    let _ = controls.set_playback(pb);
                    last_state = Some(snap.state);
                    reported = (snap.position, std::time::Instant::now());
                }
            }
        });
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub fn start(app: &AppHandle) {
    imp::start(app);
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn start(_app: &AppHandle) {}

//! Bandolier HIFI Player (Linux / Windows). Comandos que usa la interfaz.

pub mod audio;
pub mod library;
mod media;
pub mod net;
pub mod settings;

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::Serialize;
use tauri::{Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use audio::{Player, QueueOp, RepeatMode, Snapshot};
use library::{Library, LibraryData, Track};
use settings::Settings;

struct AppState {
    player: Player,
    library: Arc<Mutex<Library>>,
    settings: Arc<Mutex<Settings>>,
    data_dir: PathBuf,
    scanning: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Serialize, Clone)]
struct ScanProgress {
    done: usize,
    total: usize,
}

fn tracks_by_ids(lib: &Library, ids: &[String]) -> Vec<Track> {
    ids.iter().filter_map(|id| lib.track(id).cloned()).collect()
}

// ------------------------------------------------------------------ biblioteca

#[tauri::command]
fn get_library(state: State<'_, AppState>) -> LibraryData {
    state.library.lock().data.clone()
}

#[tauri::command]
fn is_scanning(state: State<'_, AppState>) -> bool {
    state.scanning.load(std::sync::atomic::Ordering::SeqCst)
}

fn start_scan(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    if state.scanning.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let library = state.library.clone();
    let scanning = state.scanning.clone();
    let app = app.clone();
    std::thread::spawn(move || {
        let (folders, previous, cover_dir) = {
            let lib = library.lock();
            (lib.data.folders.clone(), lib.data.tracks.clone(), lib.cover_dir.clone())
        };
        let progress_app = app.clone();
        let tracks = library::scan(&folders, &previous, &cover_dir, move |done, total| {
            let _ = progress_app.emit("scan-progress", ScanProgress { done, total });
        });
        {
            let mut lib = library.lock();
            lib.replace_tracks(tracks);
            lib.save();
        }
        scanning.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = app.emit("library-updated", ());
    });
}

#[tauri::command]
async fn add_folder(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let picked = app.dialog().file().set_title("Agregar carpeta de música").blocking_pick_folder();
    let Some(folder) = picked else { return Ok(None) };
    let path = folder.into_path().map_err(|e| e.to_string())?;
    let p = path.to_string_lossy().to_string();
    {
        let state = app.state::<AppState>();
        let mut lib = state.library.lock();
        if !lib.data.folders.contains(&p) {
            lib.data.folders.push(p.clone());
            lib.save();
        }
    }
    start_scan(&app);
    Ok(Some(p))
}

#[tauri::command]
fn remove_folder(app: tauri::AppHandle, state: State<'_, AppState>, path: String) {
    {
        let mut lib = state.library.lock();
        lib.data.folders.retain(|f| f != &path);
        lib.save();
    }
    start_scan(&app);
}

#[tauri::command]
fn rescan(app: tauri::AppHandle) {
    start_scan(&app);
}

// ------------------------------------------------------------------ reproducción

#[tauri::command]
fn play(state: State<'_, AppState>, ids: Vec<String>, index: usize) {
    let tracks = tracks_by_ids(&state.library.lock(), &ids);
    if !tracks.is_empty() {
        state.player.queue_op(QueueOp::Replace(tracks, index));
    }
}

#[tauri::command]
fn play_shuffled(state: State<'_, AppState>, ids: Vec<String>) {
    let tracks = tracks_by_ids(&state.library.lock(), &ids);
    if tracks.is_empty() {
        return;
    }
    let start = rand::random::<usize>() % tracks.len();
    state.player.queue_op(QueueOp::Shuffle(true));
    state.player.queue_op(QueueOp::Replace(tracks, start));
}

#[tauri::command]
fn enqueue(state: State<'_, AppState>, ids: Vec<String>, next: bool) {
    let tracks = tracks_by_ids(&state.library.lock(), &ids);
    state.player.queue_op(if next { QueueOp::InsertNext(tracks) } else { QueueOp::Append(tracks) });
}

#[tauri::command]
fn queue_remove(state: State<'_, AppState>, index: usize) {
    state.player.queue_op(QueueOp::Remove(index));
}

#[tauri::command]
fn queue_clear(state: State<'_, AppState>) {
    state.player.queue_op(QueueOp::Clear);
}

#[tauri::command]
fn queue_jump(state: State<'_, AppState>, index: usize) {
    state.player.queue_op(QueueOp::Jump(index));
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QueueView {
    ids: Vec<String>,
    current: Option<usize>,
    version: u64,
    /// Pistas que no están en la biblioteca (radios, DLNA).
    remote: Vec<Track>,
}

#[tauri::command]
fn get_queue(state: State<'_, AppState>) -> QueueView {
    let q = state.player.queue.lock();
    let remote = q.tracks.iter().filter(|t| t.id.starts_with("radio:") || t.id.starts_with("upnp:")).cloned().collect();
    QueueView { ids: q.tracks.iter().map(|t| t.id.clone()).collect(), current: q.current, version: q.version, remote }
}

#[tauri::command]
fn toggle_pause(state: State<'_, AppState>) {
    state.player.toggle_pause();
}

#[tauri::command]
fn set_paused(state: State<'_, AppState>, paused: bool) {
    state.player.set_paused(paused);
}

#[tauri::command]
fn stop(state: State<'_, AppState>) {
    state.player.stop();
}

#[tauri::command]
fn next(state: State<'_, AppState>) {
    state.player.next();
}

#[tauri::command]
fn prev(state: State<'_, AppState>) {
    state.player.prev();
}

#[tauri::command]
fn seek(state: State<'_, AppState>, seconds: f64) {
    state.player.seek(seconds);
}

#[tauri::command]
fn set_shuffle(state: State<'_, AppState>, on: bool) {
    state.player.queue_op(QueueOp::Shuffle(on));
}

#[tauri::command]
fn set_repeat(state: State<'_, AppState>, mode: RepeatMode) {
    state.player.queue_op(QueueOp::Repeat(mode));
}

#[tauri::command]
fn status(state: State<'_, AppState>) -> Snapshot {
    state.player.snapshot()
}

// ------------------------------------------------------------------ ajustes

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings.lock().clone()
}

/// Recibe un objeto parcial y lo mezcla con los ajustes actuales.
#[tauri::command]
fn update_settings(state: State<'_, AppState>, patch: serde_json::Value) -> Result<Settings, String> {
    let (old, new) = {
        let mut s = state.settings.lock();
        let old = s.clone();
        let mut value = serde_json::to_value(&*s).map_err(|e| e.to_string())?;
        if let (Some(obj), Some(p)) = (value.as_object_mut(), patch.as_object()) {
            for (k, v) in p {
                obj.insert(k.clone(), v.clone());
            }
        }
        *s = serde_json::from_value(value).map_err(|e| e.to_string())?;
        s.save(&state.data_dir);
        (old, s.clone())
    };
    let output_changed = old.device != new.device
        || old.wants_exclusive() != new.wants_exclusive()
        || old.wants_direct() != new.wants_direct();
    if output_changed {
        state.player.output_changed();
    } else {
        state.player.settings_changed();
    }
    Ok(new)
}

// ------------------------------------------------------------------ red

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

/// Reproduce pistas que no están en la biblioteca (DLNA).
#[tauri::command]
fn play_tracks(state: State<'_, AppState>, tracks: Vec<Track>, index: usize) {
    if !tracks.is_empty() {
        state.player.queue_op(QueueOp::Replace(tracks, index));
    }
}

#[tauri::command]
fn enqueue_tracks(state: State<'_, AppState>, tracks: Vec<Track>, next: bool) {
    if !tracks.is_empty() {
        state.player.queue_op(if next { QueueOp::InsertNext(tracks) } else { QueueOp::Append(tracks) });
    }
}

#[tauri::command]
async fn radio_search(query: String, tag: String, country: String) -> Result<Vec<net::radio::Station>, String> {
    blocking(move || net::radio::search(&query, &tag, &country)).await
}

#[tauri::command]
fn radio_play(state: State<'_, AppState>, stations: Vec<net::radio::Station>, index: usize) {
    if let Some(st) = stations.get(index) {
        net::radio::count_click(&st.uuid);
    }
    let tracks: Vec<Track> = stations.iter().map(net::radio::to_track).collect();
    if !tracks.is_empty() {
        state.player.queue_op(QueueOp::Replace(tracks, index));
    }
}

#[tauri::command]
fn radio_favorites(state: State<'_, AppState>) -> Vec<net::radio::Station> {
    net::radio::load_favorites(&state.data_dir)
}

#[tauri::command]
fn radio_set_favorites(state: State<'_, AppState>, list: Vec<net::radio::Station>) {
    net::radio::save_favorites(&state.data_dir, &list);
}

#[tauri::command]
async fn upnp_discover() -> Result<Vec<net::upnp::Server>, String> {
    blocking(|| net::upnp::discover(std::time::Duration::from_secs(3))).await
}

#[tauri::command]
async fn upnp_browse(control_url: String, id: String) -> Result<net::upnp::Listing, String> {
    blocking(move || net::upnp::browse(&control_url, &id)).await
}

/// Conecta una carpeta compartida y la agrega a la biblioteca.
#[tauri::command]
async fn smb_connect(app: tauri::AppHandle, req: net::smb::SmbRequest) -> Result<String, String> {
    let path = blocking(move || net::smb::connect(req)).await?;
    {
        let state = app.state::<AppState>();
        let mut lib = state.library.lock();
        if !lib.data.folders.contains(&path) {
            lib.data.folders.push(path.clone());
            lib.save();
        }
    }
    start_scan(&app);
    Ok(path)
}

#[tauri::command]
fn list_devices() -> Vec<audio::output::DeviceInfo> {
    audio::output::list_devices()
}

#[tauri::command]
fn platform() -> &'static str {
    std::env::consts::OS
}

// ------------------------------------------------------------------ arranque

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from("."));
            let cache_dir = app.path().app_cache_dir().unwrap_or_else(|_| data_dir.join("cache"));
            let _ = std::fs::create_dir_all(&data_dir);
            let settings = Arc::new(Mutex::new(Settings::load(&data_dir)));
            let library = Arc::new(Mutex::new(Library::load(&data_dir, &cache_dir)));
            let player = Player::new(settings.clone());
            app.manage(AppState {
                player,
                library,
                settings,
                data_dir,
                scanning: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            });
            media::start(app.handle());
            // Al abrir, busca cambios en segundo plano.
            if !app.state::<AppState>().library.lock().data.folders.is_empty() {
                start_scan(app.handle());
            }
            Ok(())
        })
        // Carátulas: cover://localhost/<clave> (en Windows http://cover.localhost/<clave>).
        .register_uri_scheme_protocol("cover", |ctx, request| {
            let key: String = request
                .uri()
                .path()
                .trim_start_matches('/')
                .chars()
                .filter(|c| c.is_ascii_hexdigit())
                .collect();
            let state = ctx.app_handle().state::<AppState>();
            let file = state.library.lock().cover_dir.join(format!("{key}.jpg"));
            match std::fs::read(&file) {
                Ok(bytes) => tauri::http::Response::builder()
                    .header("Content-Type", "image/jpeg")
                    .header("Cache-Control", "max-age=31536000")
                    .header("Access-Control-Allow-Origin", "*")
                    .body(Cow::Owned(bytes))
                    .unwrap(),
                Err(_) => tauri::http::Response::builder().status(404).body(Cow::Borrowed(&[][..])).unwrap(),
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_library,
            is_scanning,
            add_folder,
            remove_folder,
            rescan,
            play,
            play_shuffled,
            enqueue,
            queue_remove,
            queue_clear,
            queue_jump,
            get_queue,
            play_tracks,
            enqueue_tracks,
            radio_search,
            radio_play,
            radio_favorites,
            radio_set_favorites,
            upnp_discover,
            upnp_browse,
            smb_connect,
            toggle_pause,
            set_paused,
            stop,
            next,
            prev,
            seek,
            set_shuffle,
            set_repeat,
            status,
            get_settings,
            update_settings,
            list_devices,
            platform,
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar Bandolier");
}

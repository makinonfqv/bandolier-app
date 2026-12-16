//! Bandolier HIFI Player (Linux / Windows). Comandos que usa la interfaz.

pub mod audio;
pub mod library;
mod media;
pub mod playlists;
pub mod tags;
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

// ------------------------------------------------------------------ etiquetas

#[tauri::command]
async fn tags_read(paths: Vec<String>) -> Result<Vec<tags::TagInfo>, String> {
    blocking(move || paths.iter().map(|p| tags::read(std::path::Path::new(p))).collect()).await
}

#[derive(Serialize)]
struct TagsResult {
    saved: usize,
    errors: Vec<String>,
}

/// Guarda etiquetas en varias pistas y las vuelve a leer en la biblioteca.
#[tauri::command]
async fn tags_write(app: tauri::AppHandle, ids: Vec<String>, patch: tags::TagPatch) -> Result<TagsResult, String> {
    blocking(move || {
        let state = app.state::<AppState>();
        let id3_default = state.settings.lock().id3_default.clone();
        let (paths, cover_dir): (Vec<String>, PathBuf) = {
            let lib = state.library.lock();
            let mut v: Vec<String> = ids.iter().filter_map(|id| lib.track(id)).map(|t| t.path.clone()).collect();
            v.dedup();
            (v, lib.cover_dir.clone())
        };
        let mut errors = Vec::new();
        let mut saved = Vec::new();
        for p in &paths {
            let path = std::path::Path::new(p);
            match tags::write(path, &patch, &id3_default) {
                Ok(()) => saved.push(p.clone()),
                Err(e) => errors.push(format!("{}: {e}", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())),
            }
        }
        // Volver a leer las pistas guardadas (si cambió la portada, se regenera la miniatura).
        let mut fresh = Vec::new();
        for p in &saved {
            let path = std::path::Path::new(p);
            let mtime = std::fs::metadata(path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if patch.pictures.is_some() {
                if let Some(old) = state.library.lock().track(&library::stable_hash(p)).and_then(|t| t.cover.clone()) {
                    let _ = std::fs::remove_file(cover_dir.join(format!("{old}.jpg")));
                }
                let folder = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                if let Ok(info) = tags::read(path) {
                    let album = info.fields.get("album").cloned().unwrap_or_default();
                    let _ = std::fs::remove_file(cover_dir.join(format!("{}.jpg", library::stable_hash(&format!("{folder}|{album}")))));
                }
            }
            if let Some(t) = library::read_track(path, mtime, &cover_dir) {
                fresh.push(t);
            }
        }
        {
            let mut lib = state.library.lock();
            let mut tracks = lib.data.tracks.clone();
            for t in fresh {
                if let Some(slot) = tracks.iter_mut().find(|x| x.id == t.id) {
                    *slot = t;
                }
            }
            lib.replace_tracks(tracks);
            lib.save();
        }
        let _ = app.emit("library-updated", ());
        Ok(TagsResult { saved: saved.len(), errors })
    })
    .await
}

#[tauri::command]
async fn pick_image(app: tauri::AppHandle) -> Result<Option<tags::PictureData>, String> {
    let picked = app
        .dialog()
        .file()
        .set_title("Elegir portada")
        .add_filter("Imágenes", &["jpg", "jpeg", "png"])
        .blocking_pick_file();
    let Some(f) = picked else { return Ok(None) };
    let path = f.into_path().map_err(|e| e.to_string())?;
    let data = std::fs::read(&path).map_err(|e| e.to_string())?;
    if image::load_from_memory(&data).is_err() {
        return Err("el archivo no es una imagen válida".into());
    }
    use base64::Engine as _;
    Ok(Some(tags::PictureData {
        kind: "front".into(),
        mime: tags::sniff_mime(&data).into(),
        data: base64::engine::general_purpose::STANDARD.encode(&data),
    }))
}

#[tauri::command]
async fn export_image(app: tauri::AppHandle, picture: tags::PictureData) -> Result<Option<String>, String> {
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD.decode(picture.data.as_bytes()).map_err(|e| e.to_string())?;
    let ext = if tags::sniff_mime(&data) == "image/png" { "png" } else { "jpg" };
    let picked = app.dialog().file().set_title("Exportar portada").set_file_name(format!("cover.{ext}")).blocking_save_file();
    let Some(f) = picked else { return Ok(None) };
    let path = f.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, data).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().to_string()))
}

// ------------------------------------------------------------------ listas

#[tauri::command]
fn playlists_get(state: State<'_, AppState>) -> Vec<playlists::Playlist> {
    playlists::load(&state.data_dir)
}

#[tauri::command]
fn playlists_save(state: State<'_, AppState>, list: Vec<playlists::Playlist>) -> Result<(), String> {
    playlists::save(&state.data_dir, &list).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct ImportResult {
    playlist: playlists::Playlist,
    missing: usize,
}

#[tauri::command]
async fn playlist_import(app: tauri::AppHandle) -> Result<Option<ImportResult>, String> {
    let picked = app
        .dialog()
        .file()
        .set_title("Importar lista M3U")
        .add_filter("Listas M3U", &["m3u", "m3u8"])
        .blocking_pick_file();
    let Some(f) = picked else { return Ok(None) };
    let path = f.into_path().map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let (ids, missing) = playlists::import_m3u(&path, &state.library.lock());
    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Lista importada".into());
    let pl = playlists::Playlist { id: playlists::new_id(), name, tracks: ids };
    let mut list = playlists::load(&state.data_dir);
    list.push(pl.clone());
    playlists::save(&state.data_dir, &list).map_err(|e| e.to_string())?;
    Ok(Some(ImportResult { playlist: pl, missing }))
}

#[tauri::command]
async fn playlist_export(app: tauri::AppHandle, id: String) -> Result<Option<String>, String> {
    let state = app.state::<AppState>();
    let Some(pl) = playlists::load(&state.data_dir).into_iter().find(|p| p.id == id) else {
        return Err("la lista no existe".into());
    };
    let text = playlists::export_m3u8(&pl, &state.library.lock());
    let safe: String = pl.name.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let picked = app
        .dialog()
        .file()
        .set_title("Exportar lista")
        .set_file_name(format!("{safe}.m3u8"))
        .add_filter("Lista M3U8", &["m3u8"])
        .blocking_save_file();
    let Some(f) = picked else { return Ok(None) };
    let path = f.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().to_string()))
}

// ------------------------------------------------------------------ donar

const DONATE_URL: &str = "https://www.paypal.com/donate/?business=fquezada%40live.cl&no_recurring=0&item_name=Bandolier+HIFI+Player&currency_code=USD";

/// Abre la página de donación de PayPal en el navegador del sistema.
#[tauri::command]
fn open_donate(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_url(DONATE_URL, None::<&str>).map_err(|e| e.to_string())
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
        .plugin(tauri_plugin_opener::init())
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
            // En Linux la barra de título la dibuja la interfaz (estilo Windows 11 oscuro).
            #[cfg(target_os = "linux")]
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_decorations(false);
            }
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
            tags_read,
            tags_write,
            pick_image,
            export_image,
            playlists_get,
            playlists_save,
            playlist_import,
            playlist_export,
            open_donate,
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar Bandolier");
}

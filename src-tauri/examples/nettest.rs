//! Prueba de red: busca radios, decodifica unos segundos de cada una y busca servidores DLNA.
use std::path::Path;
use std::time::{Duration, Instant};

use bandolier_lib::audio::decoder::{Decoder, OpenOpts};
use bandolier_lib::net::{http, radio, upnp};

fn main() {
    let list = radio::search("", "jazz", "").expect("búsqueda");
    println!("radios jazz: {}", list.len());
    let mut tried = 0;
    for st in list.iter() {
        if tried >= 4 { break; }
        tried += 1;
        let t = radio::to_track(st);
        let t0 = Instant::now();
        match Decoder::open_range(Path::new(&t.path), None, None, OpenOpts { allow_dop: false, live: true }) {
            Ok(mut d) => {
                let mut buf = Vec::new();
                let mut frames = 0usize;
                while frames < d.rate as usize * 3 && t0.elapsed() < Duration::from_secs(15) {
                    if !d.next_chunk(&mut buf).unwrap_or(false) { break; }
                    frames += buf.len() / d.channels;
                }
                println!("OK  {} [{} {}k] {} Hz {} ch, {:.1}s decodificados, título: {:?}", st.name, st.codec, st.bitrate, d.rate, d.channels, frames as f64 / d.rate as f64, http::STREAM_TITLE.lock().unwrap().clone());
            }
            Err(e) => println!("ERR {} [{}]: {e}", st.name, st.codec),
        }
    }
    let servers = upnp::discover(Duration::from_secs(3)).unwrap_or_default();
    println!("servidores DLNA: {}", servers.len());
    for s in &servers {
        println!("  {} → {}", s.name, s.control_url);
        if let Ok(l) = upnp::browse(&s.control_url, "0") {
            println!("    raíz: {} carpetas, {} pistas", l.containers.len(), l.tracks.len());
        }
    }
}

//! Prueba del motor sin interfaz: cola, búsqueda, gapless, pausa.
use std::sync::Arc;
use std::time::Duration;
use bandolier_lib::{audio::{Player, QueueOp}, library::Library, settings::Settings};
use parking_lot::Mutex;

fn main() {
    let home = std::env::var("HOME").unwrap();
    let data = std::path::PathBuf::from(format!("{home}/Library/Application Support/cl.bandolier.hifiplayer"));
    let lib = Library::load(&data, &std::env::temp_dir());
    let album = std::env::args().nth(1).unwrap_or_else(|| "Hyperspaced".into());
    let mut tracks: Vec<_> = lib.data.tracks.iter().filter(|t| t.album == album).cloned().collect();
    tracks.sort_by_key(|t| (t.disc_number, t.track_number));
    println!("{} pistas de {album}: {} {}/{}", tracks.len(), tracks[0].codec, tracks[0].bit_depth.unwrap_or(0), tracks[0].sample_rate);
    let mut s = Settings::default();
    s.volume = 0.02;
    let player = Player::new(Arc::new(Mutex::new(s)));
    let show = |p: &Player, label: &str| {
        let sn = p.snapshot();
        println!("{label:>10}: {:?} idx={:?} pos={:.2}/{:.1} out={:?} signal={} {:?} err={:?}",
            sn.state, sn.index, sn.position, sn.duration, sn.output.as_ref().map(|o| (o.device_name.clone(), o.rate, o.os_resampling)), sn.signal.state, sn.signal.reasons, sn.error);
    };
    player.queue_op(QueueOp::Replace(tracks.clone(), 0));
    std::thread::sleep(Duration::from_millis(1500));
    show(&player, "start");
    let d = tracks[0].duration;
    player.seek(d - 2.0);
    std::thread::sleep(Duration::from_millis(600));
    show(&player, "seek");
    std::thread::sleep(Duration::from_millis(2500));
    show(&player, "gapless");
    player.set_paused(true);
    std::thread::sleep(Duration::from_millis(800));
    let a = player.snapshot().position;
    std::thread::sleep(Duration::from_millis(800));
    println!("pausa estable: {}", (player.snapshot().position - a).abs() < 0.01);
    player.set_paused(false);
    player.next();
    std::thread::sleep(Duration::from_millis(800));
    show(&player, "next");
    player.prev();
    std::thread::sleep(Duration::from_millis(800));
    show(&player, "prev");
    player.stop();
    std::thread::sleep(Duration::from_millis(400));
    show(&player, "stop");
}

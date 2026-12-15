//! Prueba del fundido cruzado: dos WAV sintéticos de 6 s, fundido de 2 s.
use std::sync::Arc;
use std::time::{Duration, Instant};
use bandolier_lib::{audio::{mix_equal_power, Player, QueueOp}, library::read_track, settings::Settings};
use parking_lot::Mutex;

fn wav(path: &std::path::Path, freq: f64) {
    let rate = 44100u32;
    let n = rate as usize * 6;
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&((36 + n * 4) as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&(rate * 4).to_le_bytes());
    v.extend_from_slice(&4u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&((n * 4) as u32).to_le_bytes());
    for i in 0..n {
        let s = ((i as f64 * freq * 2.0 * std::f64::consts::PI / rate as f64).sin() * 10000.0) as i16;
        v.extend_from_slice(&s.to_le_bytes());
        v.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, v).unwrap();
}

fn main() {
    // Curvas: a mitad del fundido ambas a -3 dB; potencia constante.
    let a = vec![1_000_000i32; 2000];
    let b = vec![1_000_000i32; 2000];
    let m = mix_equal_power(&a, &b, 2);
    println!("curva: inicio {} mitad {} fin {}", m[0], m[1000], m[1998]);

    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    std::fs::create_dir_all(dir.join("A")).unwrap();
    std::fs::create_dir_all(dir.join("B")).unwrap();
    wav(&dir.join("A/uno.wav"), 440.0);
    wav(&dir.join("B/dos.wav"), 660.0);
    let cover = std::env::temp_dir();
    let t1 = read_track(&dir.join("A/uno.wav"), 0, &cover).unwrap();
    let t2 = read_track(&dir.join("B/dos.wav"), 0, &cover).unwrap();
    println!("álbumes: {:?} / {:?}", t1.album, t2.album);
    let mut s = Settings::default();
    s.volume = 0.001;
    s.crossfade = true;
    s.crossfade_secs = 2.0;
    let player = Player::new(Arc::new(Mutex::new(s)));
    player.queue_op(QueueOp::Replace(vec![t1, t2], 0));
    let t0 = Instant::now();
    let mut last = None;
    while t0.elapsed() < Duration::from_secs(11) {
        let sn = player.snapshot();
        if sn.index != last {
            println!("{:>5.2}s → pista {:?} pos {:.2}", t0.elapsed().as_secs_f64(), sn.index, sn.position);
            last = sn.index;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let sn = player.snapshot();
    println!("final: {:?} idx={:?} err={:?}", sn.state, sn.index, sn.error);
}

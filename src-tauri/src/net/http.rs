//! Lectura de audio por HTTP: archivos de servidores DLNA/UPnP (con saltos
//! mediante `Range`) y radios por Internet (flujo continuo con metadatos ICY).

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, Result};

pub const USER_AGENT: &str = concat!("Bandolier/", env!("CARGO_PKG_VERSION"));

/// Título que anuncia la radio que suena (metadatos ICY «StreamTitle»).
pub static STREAM_TITLE: Mutex<Option<String>> = Mutex::new(None);

pub fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(USER_AGENT)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(20))
        .build()
}

pub fn is_remote(path: &str) -> bool {
    path.starts_with("http://") || path.starts_with("https://")
}

struct Icy {
    every: usize,
    left: usize,
}

pub struct HttpSource {
    url: String,
    agent: ureq::Agent,
    reader: Box<dyn Read + Send + Sync>,
    pos: u64,
    len: Option<u64>,
    seekable: bool,
    icy: Option<Icy>,
    pub content_type: String,
}

impl HttpSource {
    /// `live`: radio (pide metadatos ICY, sin saltos).
    pub fn open(url: &str, live: bool) -> Result<Self> {
        let agent = agent();
        let url = if live { resolve_playlist(&agent, url)? } else { url.to_string() };
        let mut req = agent.get(&url);
        if live {
            req = req.set("Icy-MetaData", "1");
        }
        let resp = req.call().map_err(|e| anyhow!("{url}: {e}"))?;
        let content_type = resp.header("content-type").unwrap_or("").to_ascii_lowercase();
        let len = resp.header("content-length").and_then(|v| v.parse::<u64>().ok());
        let ranges = resp.header("accept-ranges").map(|v| v.contains("bytes")).unwrap_or(false);
        let icy = resp
            .header("icy-metaint")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| *n > 0)
            .map(|n| Icy { every: n, left: n });
        *STREAM_TITLE.lock().unwrap() = None;
        Ok(HttpSource {
            url: url.clone(),
            agent,
            reader: resp.into_reader(),
            pos: 0,
            len: if live { None } else { len },
            seekable: !live && ranges && len.is_some(),
            icy,
            content_type,
        })
    }

    /// Extensión que corresponde al contenido (para elegir el decodificador).
    pub fn ext(&self) -> String {
        let path = self.url.split(['?', '#']).next().unwrap_or("");
        let from_url = path.rsplit('/').next().and_then(|f| f.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase());
        let ct = self.content_type.split(';').next().unwrap_or("").trim();
        let from_type = match ct {
            "audio/flac" | "audio/x-flac" => "flac",
            "audio/mpeg" | "audio/mp3" | "audio/mpeg3" => "mp3",
            "audio/aac" | "audio/aacp" | "audio/x-aac" => "aac",
            "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
            "audio/ogg" | "application/ogg" | "audio/vorbis" => "ogg",
            "audio/opus" => "opus",
            "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
            "audio/aiff" | "audio/x-aiff" => "aiff",
            "audio/x-ape" | "audio/ape" => "ape",
            "audio/x-wavpack" | "audio/wavpack" => "wv",
            "audio/dsf" | "audio/x-dsf" => "dsf",
            "audio/dff" | "audio/x-dff" => "dff",
            _ => "",
        };
        if !from_type.is_empty() {
            return from_type.to_string();
        }
        from_url.filter(|e| e.len() <= 4).unwrap_or_default()
    }

    fn reopen_at(&mut self, at: u64) -> io::Result<()> {
        let resp = self
            .agent
            .get(&self.url)
            .set("Range", &format!("bytes={at}-"))
            .call()
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        if resp.status() != 206 && at > 0 {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "el servidor no permite saltos"));
        }
        self.reader = resp.into_reader();
        self.pos = at;
        Ok(())
    }
}

fn parse_icy(meta: &[u8]) {
    let text = String::from_utf8_lossy(meta);
    if let Some(start) = text.find("StreamTitle='") {
        let rest = &text[start + 13..];
        let end = rest.find("';").or_else(|| rest.rfind('\'')).unwrap_or(rest.len());
        let title = rest[..end].trim().to_string();
        *STREAM_TITLE.lock().unwrap() = (!title.is_empty()).then_some(title);
    }
}

impl Read for HttpSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Some(icy) = self.icy.as_mut() else {
            let n = self.reader.read(buf)?;
            self.pos += n as u64;
            return Ok(n);
        };
        if icy.left == 0 {
            let mut len = [0u8; 1];
            self.reader.read_exact(&mut len)?;
            let mut meta = vec![0u8; len[0] as usize * 16];
            self.reader.read_exact(&mut meta)?;
            if !meta.is_empty() {
                parse_icy(&meta);
            }
            icy.left = icy.every;
        }
        let want = buf.len().min(icy.left);
        let n = self.reader.read(&mut buf[..want])?;
        icy.left -= n;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for HttpSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => match self.len {
                Some(l) => l as i128 + d as i128,
                None => return Err(io::Error::new(io::ErrorKind::Unsupported, "longitud desconocida")),
            },
        };
        if target < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "posición negativa"));
        }
        let target = target as u64;
        if target == self.pos {
            return Ok(target);
        }
        // Saltos cortos hacia adelante: leer y descartar es más rápido que reconectar.
        if target > self.pos && target - self.pos < 256 * 1024 {
            let skip = target - self.pos;
            io::copy(&mut (&mut *self).take(skip), &mut io::sink())?;
            return Ok(self.pos);
        }
        if !self.seekable {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "flujo sin saltos"));
        }
        self.reopen_at(target)?;
        Ok(target)
    }
}

impl symphonia::core::io::MediaSource for HttpSource {
    fn is_seekable(&self) -> bool {
        self.seekable
    }
    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

/// Las radios a veces entregan una lista (.pls / .m3u) en vez del flujo.
fn resolve_playlist(agent: &ureq::Agent, url: &str) -> Result<String> {
    let lower = url.to_ascii_lowercase();
    let path = lower.split('?').next().unwrap_or("");
    if !(path.ends_with(".pls") || path.ends_with(".m3u") || path.ends_with(".m3u8")) {
        return Ok(url.to_string());
    }
    let text = agent.get(url).call().map_err(|e| anyhow!("{url}: {e}"))?.into_string()?;
    if text.contains("#EXT-X-") {
        return Err(anyhow!("las radios HLS aún no están soportadas"));
    }
    text.lines()
        .map(|l| l.trim())
        .map(|l| l.split_once('=').filter(|(k, _)| k.to_ascii_lowercase().starts_with("file")).map(|(_, v)| v).unwrap_or(l))
        .find(|l| is_remote(l))
        .map(|s| s.to_string())
        .ok_or_else(|| anyhow!("lista de radio sin direcciones"))
}

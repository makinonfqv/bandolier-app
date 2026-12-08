//! Servidores de música DLNA/UPnP (MinimServer, Plex, Jellyfin, Asset, NAS...):
//! descubrimiento SSDP y navegación del ContentDirectory.

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde::Serialize;

use super::http::agent;
use crate::library::{stable_hash, Track};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub name: String,
    pub location: String,
    pub control_url: String,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Container {
    pub id: String,
    pub title: String,
    pub count: Option<u32>,
    pub art: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub containers: Vec<Container>,
    pub tracks: Vec<Track>,
}

/// Busca servidores en la red local durante `wait`.
pub fn discover(wait: Duration) -> Result<Vec<Server>> {
    let sock = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))?;
    sock.set_read_timeout(Some(Duration::from_millis(250)))?;
    let _ = sock.set_multicast_ttl_v4(4);
    let dest = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
    for st in ["urn:schemas-upnp-org:device:MediaServer:1", "urn:schemas-upnp-org:service:ContentDirectory:1"] {
        let msg = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\nUSER-AGENT: Bandolier/1 UPnP/1.1\r\n\r\n"
        );
        let _ = sock.send_to(msg.as_bytes(), dest);
        let _ = sock.send_to(msg.as_bytes(), dest);
    }
    let mut locations: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    let start = Instant::now();
    let mut buf = [0u8; 4096];
    while start.elapsed() < wait {
        let Ok((n, _)) = sock.recv_from(&mut buf) else { continue };
        let text = String::from_utf8_lossy(&buf[..n]);
        for line in text.lines() {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("location") {
                    let v = v.trim().to_string();
                    if seen.insert(v.clone()) {
                        locations.push(v);
                    }
                }
            }
        }
    }
    let mut servers: Vec<Server> = locations.iter().filter_map(|l| describe(l).ok()).collect();
    let mut names = HashSet::new();
    servers.retain(|s| names.insert(s.control_url.clone()));
    servers.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(servers)
}

fn child_text<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.children().find(|c| c.tag_name().name() == name).and_then(|c| c.text()).map(|t| t.trim())
}

/// URL absoluta a partir de una relativa del servidor.
fn join_url(base: &str, rel: &str) -> String {
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    let host_end = base[scheme_end..].find('/').map(|i| i + scheme_end).unwrap_or(base.len());
    if rel.starts_with('/') {
        format!("{}{}", &base[..host_end], rel)
    } else {
        let dir_end = base.rfind('/').filter(|i| *i >= host_end).map(|i| i + 1).unwrap_or(base.len());
        let mut b = base[..dir_end].to_string();
        if !b.ends_with('/') {
            b.push('/');
        }
        b + rel
    }
}

fn describe(location: &str) -> Result<Server> {
    let xml = agent().get(location).call()?.into_string()?;
    let doc = roxmltree::Document::parse(&xml)?;
    let base = doc
        .descendants()
        .find(|n| n.tag_name().name() == "URLBase")
        .and_then(|n| n.text())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| location.to_string());
    let device = doc
        .descendants()
        .find(|n| n.tag_name().name() == "device" && child_text(*n, "deviceType").map(|t| t.contains("MediaServer")).unwrap_or(false))
        .or_else(|| doc.descendants().find(|n| n.tag_name().name() == "device"))
        .ok_or_else(|| anyhow!("sin dispositivo"))?;
    let name = child_text(device, "friendlyName").unwrap_or("Servidor").to_string();
    let control = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "service")
        .find(|n| child_text(*n, "serviceType").map(|t| t.contains("ContentDirectory")).unwrap_or(false))
        .and_then(|n| child_text(n, "controlURL"))
        .ok_or_else(|| anyhow!("{name}: no ofrece ContentDirectory"))?;
    let icon = device
        .descendants()
        .filter(|n| n.tag_name().name() == "icon")
        .filter_map(|n| {
            let w: u32 = child_text(n, "width").and_then(|w| w.parse().ok()).unwrap_or(0);
            let mime = child_text(n, "mimetype").unwrap_or("");
            child_text(n, "url").map(|u| (w, mime.contains("png"), u))
        })
        .max_by_key(|(w, png, _)| (*png, *w))
        .map(|(_, _, u)| join_url(&base, u));
    Ok(Server { name, location: location.to_string(), control_url: join_url(&base, control), icon })
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn browse_page(control_url: &str, id: &str, start: u32) -> Result<(String, u32)> {
    let body = format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">"#,
            r#"<s:Body><u:Browse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1"><ObjectID>{}</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag>"#,
            r#"<Filter>*</Filter><StartingIndex>{}</StartingIndex><RequestedCount>500</RequestedCount><SortCriteria></SortCriteria></u:Browse></s:Body></s:Envelope>"#
        ),
        xml_escape(id),
        start
    );
    let resp = agent()
        .post(control_url)
        .set("Content-Type", "text/xml; charset=\"utf-8\"")
        .set("SOAPAction", "\"urn:schemas-upnp-org:service:ContentDirectory:1#Browse\"")
        .send_string(&body)
        .map_err(|e| anyhow!("el servidor no respondió: {e}"))?
        .into_string()?;
    let doc = roxmltree::Document::parse(&resp)?;
    let result = doc.descendants().find(|n| n.tag_name().name() == "Result").and_then(|n| n.text()).unwrap_or("").to_string();
    let total = doc
        .descendants()
        .find(|n| n.tag_name().name() == "TotalMatches")
        .and_then(|n| n.text())
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0);
    Ok((result, total))
}

/// "H:MM:SS.mmm" → segundos.
fn parse_duration(s: &str) -> f64 {
    let mut total = 0.0;
    for part in s.split(':') {
        total = total * 60.0 + part.parse::<f64>().unwrap_or(0.0);
    }
    total
}

fn codec_of(mime: &str) -> (&'static str, bool) {
    let m = mime.to_ascii_lowercase();
    match () {
        _ if m.contains("flac") => ("FLAC", true),
        _ if m.contains("wav") => ("WAV", true),
        _ if m.contains("aiff") => ("AIFF", true),
        _ if m.contains("ape") => ("APE", true),
        _ if m.contains("wavpack") => ("WAVPACK", true),
        _ if m.contains("dsf") || m.contains("dff") || m.contains("dsd") => ("DSD", true),
        _ if m.contains("mpeg") || m.contains("mp3") => ("MP3", false),
        _ if m.contains("mp4") || m.contains("m4a") => ("M4A", false),
        _ if m.contains("aac") => ("AAC", false),
        _ if m.contains("opus") => ("OPUS", false),
        _ if m.contains("ogg") || m.contains("vorbis") => ("OGG", false),
        _ => ("AUDIO", false),
    }
}

fn parse_didl(xml: &str, server: &str, out: &mut Listing) -> Result<()> {
    let doc = roxmltree::Document::parse(xml)?;
    let root = doc.root_element();
    for node in root.children().filter(|n| n.is_element()) {
        let title = child_text(node, "title").unwrap_or("").to_string();
        let art = child_text(node, "albumArtURI").map(|s| s.to_string());
        match node.tag_name().name() {
            "container" => out.containers.push(Container {
                id: node.attribute("id").unwrap_or("").to_string(),
                title,
                count: node.attribute("childCount").and_then(|c| c.parse().ok()),
                art,
            }),
            "item" => {
                let class = child_text(node, "class").unwrap_or("");
                if !class.contains("audioItem") {
                    continue;
                }
                // Primer recurso de audio que no sea PCM crudo (L16), que no se puede leer sin cabecera.
                let res = node
                    .children()
                    .filter(|c| c.tag_name().name() == "res")
                    .filter(|c| {
                        let p = c.attribute("protocolInfo").unwrap_or("");
                        p.contains("audio") && !p.to_ascii_lowercase().contains("audio/l16")
                    })
                    .next();
                let Some(res) = res else { continue };
                let Some(url) = res.text().map(|t| t.trim().to_string()) else { continue };
                let mime = res.attribute("protocolInfo").and_then(|p| p.split(':').nth(2)).unwrap_or("");
                let (codec, lossless) = codec_of(mime);
                let artist = child_text(node, "artist").or_else(|| child_text(node, "creator")).unwrap_or("Artista desconocido").to_string();
                let album = child_text(node, "album").unwrap_or("").to_string();
                let album_artist = node
                    .children()
                    .find(|c| c.tag_name().name() == "artist" && c.attribute("role").map(|r| r.eq_ignore_ascii_case("AlbumArtist")).unwrap_or(false))
                    .and_then(|c| c.text())
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| artist.clone());
                let bits = res.attribute("bitsPerSample").and_then(|b| b.parse::<u32>().ok());
                let rate = res.attribute("sampleFrequency").and_then(|b| b.parse::<u32>().ok()).unwrap_or(0);
                let bitrate = res.attribute("bitrate").and_then(|b| b.parse::<u32>().ok()).map(|b| b * 8 / 1000);
                out.tracks.push(Track {
                    id: format!("upnp:{}", stable_hash(&format!("{server}|{url}"))),
                    path: url,
                    folder: String::new(),
                    title,
                    artist,
                    album_artist,
                    album,
                    year: child_text(node, "date").and_then(|d| d.get(0..4)).and_then(|y| y.parse().ok()),
                    track_number: child_text(node, "originalTrackNumber").and_then(|n| n.parse().ok()),
                    disc_number: child_text(node, "originalDiscNumber").and_then(|n| n.parse().ok()),
                    genre: child_text(node, "genre").map(|s| s.to_string()),
                    duration: res.attribute("duration").map(parse_duration).unwrap_or(0.0),
                    sample_rate: rate,
                    bit_depth: if lossless { bits.or(Some(16)) } else { None },
                    channels: res.attribute("nrAudioChannels").and_then(|c| c.parse().ok()).unwrap_or(2),
                    bitrate,
                    codec: codec.to_string(),
                    lossless,
                    rg_track_gain: None,
                    rg_track_peak: None,
                    rg_album_gain: None,
                    rg_album_peak: None,
                    cover: art,
                    mtime: 0,
                    start: None,
                    end: None,
                });
            }
            _ => {}
        }
    }
    Ok(())
}

/// Contenido de la carpeta `id` ("0" = raíz) del servidor.
pub fn browse(control_url: &str, id: &str) -> Result<Listing> {
    let mut out = Listing { containers: vec![], tracks: vec![] };
    let mut start = 0u32;
    loop {
        let (didl, total) = browse_page(control_url, id, start)?;
        parse_didl(&didl, control_url, &mut out)?;
        let n = count_entries(&didl);
        start += n;
        if n == 0 || start >= total || start >= 10_000 {
            break;
        }
    }
    Ok(out)
}

fn count_entries(didl: &str) -> u32 {
    roxmltree::Document::parse(didl)
        .map(|d| d.root_element().children().filter(|n| n.is_element()).count() as u32)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_y_didl() {
        assert_eq!(join_url("http://10.0.0.2:9790/desc.xml", "/ctl"), "http://10.0.0.2:9790/ctl");
        assert_eq!(join_url("http://10.0.0.2:9790/dev/desc.xml", "ctl"), "http://10.0.0.2:9790/dev/ctl");
        assert!((parse_duration("0:04:05.500") - 245.5).abs() < 1e-9);
        let didl = r#"<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/">
<container id="1$2" parentID="0" childCount="12"><dc:title>Álbumes</dc:title><upnp:class>object.container</upnp:class></container>
<item id="9" parentID="1"><dc:title>So What</dc:title><upnp:artist>Miles Davis</upnp:artist><upnp:album>Kind of Blue</upnp:album><upnp:originalTrackNumber>1</upnp:originalTrackNumber><upnp:class>object.item.audioItem.musicTrack</upnp:class>
<res protocolInfo="http-get:*:audio/x-flac:*" duration="0:09:22.000" sampleFrequency="96000" bitsPerSample="24" nrAudioChannels="2">http://10.0.0.2:9790/minimserver/x.flac</res></item></DIDL-Lite>"#;
        let mut l = Listing { containers: vec![], tracks: vec![] };
        parse_didl(didl, "s", &mut l).unwrap();
        assert_eq!(l.containers[0].count, Some(12));
        let t = &l.tracks[0];
        assert_eq!((t.codec.as_str(), t.sample_rate, t.bit_depth, t.track_number), ("FLAC", 96000, Some(24), Some(1)));
        assert_eq!(count_entries(didl), 2);
    }
}

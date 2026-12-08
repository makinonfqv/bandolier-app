//! Carpetas compartidas (SMB / Samba / Windows): se conectan con las
//! herramientas del sistema y luego se tratan como una carpeta más.
//! Linux: GVFS (`gio mount`, igual que el gestor de archivos) →
//! `/run/user/<uid>/gvfs/smb-share:server=…,share=…`. Windows: ruta UNC `\\servidor\recurso`.

use std::path::PathBuf;

use anyhow::{bail, Result};
use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SmbRequest {
    pub server: String,
    pub share: String,
    /// Subcarpeta dentro del recurso compartido (opcional).
    pub path: String,
    pub user: String,
    pub password: String,
    pub domain: String,
}

/// Acepta "servidor", "smb://servidor/recurso/sub" o "\\servidor\recurso".
fn normalize(req: &mut SmbRequest) {
    let raw = req.server.trim().replace('\\', "/");
    let raw = raw.trim_start_matches("smb://").trim_start_matches('/').to_string();
    let mut parts = raw.split('/').filter(|p| !p.is_empty());
    req.server = parts.next().unwrap_or("").to_string();
    if let Some(share) = parts.next() {
        if req.share.trim().is_empty() {
            req.share = share.to_string();
            let rest: Vec<&str> = parts.collect();
            if !rest.is_empty() && req.path.trim().is_empty() {
                req.path = rest.join("/");
            }
        }
    }
    req.share = req.share.trim().trim_matches(['/', '\\']).to_string();
    req.path = req.path.trim().trim_matches(['/', '\\']).replace('\\', "/");
}

fn with_sub(mut base: PathBuf, sub: &str) -> PathBuf {
    for p in sub.split('/').filter(|p| !p.is_empty()) {
        base.push(p);
    }
    base
}

#[cfg(target_os = "linux")]
pub fn connect(mut req: SmbRequest) -> Result<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    normalize(&mut req);
    if req.server.is_empty() || req.share.is_empty() {
        bail!("Indica el servidor y la carpeta compartida");
    }
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
    let gvfs = PathBuf::from(runtime).join("gvfs");
    let find = || -> Option<PathBuf> {
        let want_server = req.server.to_lowercase();
        let want_share = req.share.to_lowercase();
        std::fs::read_dir(&gvfs).ok()?.flatten().map(|e| e.path()).find(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            n.starts_with("smb-share:")
                && n.contains(&format!("server={want_server}"))
                && n.split(',').any(|kv| kv == format!("share={want_share}"))
        })
    };
    if find().is_none() {
        let uri = format!("smb://{}/{}", req.server, req.share);
        let mut cmd = Command::new("gio");
        cmd.arg("mount");
        if req.user.trim().is_empty() {
            cmd.arg("--anonymous");
        }
        let mut child = cmd
            .arg(&uri)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| anyhow::anyhow!("No se encontró «gio» (paquete gvfs). Monta la carpeta desde el gestor de archivos y agrégala como carpeta normal."))?;
        if let Some(mut stdin) = child.stdin.take() {
            // Respuestas a las preguntas de gio: usuario, dominio, contraseña.
            let domain = if req.domain.trim().is_empty() { "WORKGROUP" } else { req.domain.trim() };
            let _ = write!(stdin, "{}\n{}\n{}\n", req.user.trim(), domain, req.password);
        }
        let start = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait()? {
                break Some(s);
            }
            if start.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                break None;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            use std::io::Read;
            let _ = e.read_to_string(&mut err);
        }
        match status {
            Some(s) if s.success() => {}
            Some(_) if err.to_lowercase().contains("already mounted") => {}
            Some(_) => bail!("No se pudo conectar a {uri}: {}", err.trim()),
            None => bail!("El servidor {} no respondió", req.server),
        }
    }
    let base = find().ok_or_else(|| anyhow::anyhow!("La carpeta se montó pero no aparece en GVFS"))?;
    let full = with_sub(base, &req.path);
    if !full.is_dir() {
        bail!("No existe la carpeta «{}» en el recurso compartido", req.path);
    }
    Ok(full.to_string_lossy().to_string())
}

#[cfg(target_os = "windows")]
pub fn connect(mut req: SmbRequest) -> Result<String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    normalize(&mut req);
    if req.server.is_empty() || req.share.is_empty() {
        bail!("Indica el servidor y la carpeta compartida");
    }
    let unc = format!(r"\\{}\{}", req.server, req.share);
    if std::fs::read_dir(&unc).is_err() && !req.user.trim().is_empty() {
        let user = if req.domain.trim().is_empty() { req.user.trim().to_string() } else { format!(r"{}\{}", req.domain.trim(), req.user.trim()) };
        let out = Command::new("net")
            .args(["use", &unc, &req.password, &format!("/user:{user}"), "/persistent:yes"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
            bail!("No se pudo conectar a {unc}: {msg}");
        }
    }
    let full = with_sub(PathBuf::from(&unc), &req.path);
    if std::fs::read_dir(&full).is_err() {
        bail!("No se puede abrir {}. Revisa el nombre, el usuario y la contraseña.", full.display());
    }
    Ok(full.to_string_lossy().to_string())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn connect(mut req: SmbRequest) -> Result<String> {
    normalize(&mut req);
    // macOS (solo desarrollo): carpetas ya montadas en /Volumes.
    let full = with_sub(PathBuf::from("/Volumes").join(&req.share), &req.path);
    if !full.is_dir() {
        bail!("Monta {} desde el Finder primero", req.share);
    }
    Ok(full.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normaliza() {
        let mut r = SmbRequest { server: "smb://nas.local/Musica/FLAC".into(), ..Default::default() };
        normalize(&mut r);
        assert_eq!((r.server.as_str(), r.share.as_str(), r.path.as_str()), ("nas.local", "Musica", "FLAC"));
        let mut r = SmbRequest { server: r"\\NAS\Music".into(), ..Default::default() };
        normalize(&mut r);
        assert_eq!((r.server.as_str(), r.share.as_str()), ("NAS", "Music"));
    }
}

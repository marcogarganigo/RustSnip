//! Upload destinations: local/network folder, Imgur (client ID) and fully
//! configurable HTTP endpoints. HTTP uploads use POST multipart or raw PUT.

use crate::config::{Config, Paths, UploadDestination, UploadKind};
use crate::util::json_path;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(30))
            .timeout_write(Duration::from_secs(30))
            .build()
    })
}

fn is_reserved_device(stem: &str) -> bool {
    let up = stem.trim().to_ascii_uppercase();
    matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((up.starts_with("COM") || up.starts_with("LPT")) && up.len() == 4 && up.as_bytes()[3].is_ascii_digit() && up.as_bytes()[3] != b'0')
}

fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    let mut t = cleaned.trim().trim_matches('.').to_string();
    if t.is_empty() {
        return "capture.png".into();
    }
    let stem = t.split('.').next().unwrap_or("");
    if is_reserved_device(stem) {
        t.insert(0, '_');
    }
    t
}

/// Field names go inside a quoted Content-Disposition parameter, so strip
/// everything that could break out of the quoted string or the header line.
fn sanitize_field(field: &str) -> String {
    let cleaned: String = field.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\\')).collect();
    let t = cleaned.trim();
    if t.is_empty() {
        "file".into()
    } else {
        t.to_string()
    }
}

fn folder_upload(dest_folder: &str, paths: &Paths, file_name: &str, png_bytes: &[u8], saved_path: Option<&Path>) -> Result<String, String> {
    let dir = if dest_folder.trim().is_empty() {
        paths.uploads_dir.clone()
    } else {
        PathBuf::from(dest_folder.trim())
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create upload folder {}: {e}", dir.display()))?;
    let name = sanitize_file_name(file_name);
    let target = dir.join(name);
    if let Some(saved) = saved_path {
        let same = saved.canonicalize().ok().zip(target.canonicalize().ok()).map(|(a, b)| a == b).unwrap_or(false);
        if !same {
            if target.exists() {
                // avoid overwriting: add a numeric suffix
                let stem = target.file_stem().and_then(|s| s.to_str()).unwrap_or("capture").to_string();
                let ext = target.extension().and_then(|s| s.to_str()).unwrap_or("png").to_string();
                let mut i = 1;
                let mut candidate = target.clone();
                while candidate.exists() {
                    candidate = dir.join(format!("{stem}_{i}.{ext}"));
                    i += 1;
                }
                std::fs::copy(saved, &candidate).map_err(|e| format!("Copy to upload folder: {e}"))?;
                return Ok(candidate.to_string_lossy().to_string());
            }
            std::fs::copy(saved, &target).map_err(|e| format!("Copy to upload folder: {e}"))?;
        }
    } else {
        std::fs::write(&target, png_bytes).map_err(|e| format!("Write upload file: {e}"))?;
    }
    Ok(target.to_string_lossy().to_string())
}

fn build_multipart(boundary: &str, field: &str, file_name: &str, mime: &str, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(data.len() + 512);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(format!("Content-Disposition: form-data; name=\"{field}\"; filename=\"{file_name}\"\r\n").as_bytes());
    body.extend_from_slice(format!("Content-Type: {mime}\r\n\r\n").as_bytes());
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

fn make_boundary() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("----RustSnipBoundary{:x}{:x}", t, std::process::id())
}

fn http_upload(
    url: &str,
    method: &str,
    field: &str,
    headers: &[(String, String)],
    response_path: &str,
    response_header: &str,
    file_name: &str,
    bytes: &[u8],
) -> Result<String, String> {
    if url.trim().is_empty() {
        return Err("Upload URL is empty.".into());
    }
    let url = url.trim();
    let file_name = sanitize_file_name(file_name);
    let mime = match Path::new(&file_name).extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("mp4") => "video/mp4",
        _ => "image/png",
    };
    let boundary = make_boundary();
    if method.eq_ignore_ascii_case("PUT") {
        // raw PUT path: bytes are the whole body
        let req = agent().put(url).set("Content-Type", mime);
        finish_request(req, bytes, headers, response_path, response_header)
    } else {
        let body = build_multipart(&boundary, &sanitize_field(field), &file_name, mime, bytes);
        let req = agent()
            .post(url)
            .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"));
        finish_request(req, &body, headers, response_path, response_header)
    }
}

fn finish_request(
    req: ureq::Request,
    body: &[u8],
    headers: &[(String, String)],
    response_path: &str,
    response_header: &str,
) -> Result<String, String> {
    let mut req = req;
    for (k, v) in headers {
        if !k.trim().is_empty() {
            req = req.set(k.trim(), v);
        }
    }
    let resp = match req.send_bytes(body) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let mut text = String::new();
            let _ = r.into_reader().take(8 * 1024).read_to_string(&mut text);
            let short: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
            return Err(format!("Server returned HTTP {code}{}", if short.is_empty() { String::new() } else { format!(": {short}") }));
        }
        Err(e) => return Err(format!("Network error: {e}")),
    };
    let header_val = if !response_header.trim().is_empty() {
        resp.header(response_header.trim()).map(|s| s.to_string())
    } else {
        None
    };
    if let Some(v) = header_val {
        if !v.trim().is_empty() {
            return Ok(v.trim().to_string());
        }
    }
    let mut text = String::new();
    resp.into_reader().take(4 * 1024 * 1024).read_to_string(&mut text).map_err(|e| format!("Read response: {e}"))?;
    if response_path.trim().is_empty() && response_header.trim().is_empty() {
        let t = text.trim();
        if t.is_empty() {
            return Ok(String::new());
        }
        // If it looks like JSON, try common fields before giving up.
        if t.starts_with('{') {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
                for p in ["url", "link", "data.link", "data.url", "files.0.url", "file.url", "location"] {
                    if let Some(s) = json_path(&v, p).and_then(|x| x.as_str()) {
                        if !s.is_empty() {
                            return Ok(s.to_string());
                        }
                    }
                }
            }
        }
        return Ok(t.to_string());
    }
    if !response_path.trim().is_empty() {
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("Response is not valid JSON: {e}"))?;
        let val = json_path(&v, response_path.trim()).ok_or_else(|| format!("JSON path `{}` was not found in the response.", response_path.trim()))?;
        let s = match val {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string().trim_matches('"').to_string(),
        };
        if s.is_empty() {
            return Err("The upload response contained an empty URL.".into());
        }
        return Ok(s);
    }
    // response_header was requested but is missing: do not fall back to the
    // raw body, which is usually JSON and not a URL.
    Err(format!("Response header `{}` was not present.", response_header.trim()))
}

/// Upload an image using a destination. Returns the uploaded URL or file path.
pub fn upload_image(
    _cfg: &Config,
    paths: &Paths,
    dest: &UploadDestination,
    file_name: &str,
    png_bytes: &[u8],
    saved_path: Option<&Path>,
) -> Result<String, String> {
    if !dest.enabled {
        return Err(format!("Upload destination \"{}\" is disabled.", dest.name));
    }
    match &dest.kind {
        UploadKind::Folder { folder } => folder_upload(folder, paths, file_name, png_bytes, saved_path),
        UploadKind::Imgur { client_id } => {
            if client_id.trim().is_empty() {
                return Err("Imgur Client ID is empty. Add it in the Uploads tab.".into());
            }
            let headers = vec![("Authorization".to_string(), format!("Client-ID {}", client_id.trim()))];
            http_upload("https://api.imgur.com/3/image", "POST", "image", &headers, "data.link", "", file_name, png_bytes)
        }
        UploadKind::Http { url, method, field, headers, response_path, response_header } => {
            http_upload(url, method, field, headers, response_path, response_header, file_name, png_bytes)
        }
    }
}

/// Pick the destination requested by id, else the configured default, else the
/// first enabled destination.
pub fn resolve_destination<'a>(cfg: &'a Config, id: &str) -> Option<&'a UploadDestination> {
    if !id.is_empty() {
        if let Some(d) = cfg.uploads.iter().find(|u| u.id == id && u.enabled) {
            return Some(d);
        }
    }
    cfg.default_upload_destination()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn folder_upload_writes_file() {
        let tmp = std::env::temp_dir().join(format!("qc_upload_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let paths = Paths {
            portable: true,
            data_dir: tmp.clone(),
            config_file: tmp.join("config.json"),
            db_file: tmp.join("history.db"),
            captures_dir: tmp.join("Captures"),
            uploads_dir: tmp.join("Uploads"),
            cache_dir: tmp.join("Cache"),
            log_file: tmp.join("log.txt"),
            exe_dir: tmp.clone(),
        };
        let cfg = Config::default();
        let dest = UploadDestination { kind: UploadKind::Folder { folder: String::new() }, ..UploadDestination::default() };
        let url = upload_image(&cfg, &paths, &dest, "hello.png", b"PNGDATA", None).unwrap();
        let p = PathBuf::from(&url);
        assert!(p.exists());
        assert_eq!(std::fs::read(&p).unwrap(), b"PNGDATA");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sanitize_strips_unsafe_names_and_fields() {
        assert_eq!(sanitize_file_name("a\"b\r\nc.png"), "a_b__c.png");
        assert_eq!(sanitize_file_name("..\\..\\x.png"), "_.._x.png");
        assert_eq!(sanitize_file_name(".."), "capture.png");
        assert_eq!(sanitize_file_name("CON.png"), "_CON.png");
        assert_eq!(sanitize_file_name("com1"), "_com1");
        assert_eq!(sanitize_file_name("console.png"), "console.png");
        assert_eq!(sanitize_field("fi\"le\r\n"), "file");
        assert_eq!(sanitize_field("  "), "file");
        assert_eq!(sanitize_field(" image "), "image");
    }

    #[test]
    fn missing_response_header_is_an_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut tmp = [0u8; 4096];
            // Drain the full request before replying so the client never sees a reset.
            stream.set_read_timeout(Some(Duration::from_millis(300))).ok();
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            let body = b"{\"ok\":true}";
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.write_all(body);
            let _ = stream.flush();
        });
        let dest = UploadDestination {
            id: "t".into(),
            name: "test".into(),
            enabled: true,
            kind: UploadKind::Http {
                url: format!("http://{addr}/upload"),
                method: "PUT".into(),
                field: String::new(),
                headers: vec![],
                response_path: String::new(),
                response_header: "X-Url".into(),
            },
        };
        let paths = Paths::detect();
        let cfg = Config::default();
        let err = upload_image(&cfg, &paths, &dest, "shot.png", b"IMAGEDATA", None).unwrap_err();
        assert!(err.contains("X-Url"), "unexpected error: {err}");
        handle.join().unwrap();
    }

    #[test]
    fn http_multipart_upload_parses_json_path() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut header_end = None;
            let mut content_len = 0usize;
            loop {
                let n = stream.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if header_end.is_none() {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let hs = String::from_utf8_lossy(&buf[..pos]);
                        for line in hs.lines() {
                            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                }
                if let Some(he) = header_end {
                    if buf.len() >= he + content_len {
                        break;
                    }
                }
            }
            let hs = String::from_utf8_lossy(&buf);
            assert!(hs.contains("Authorization: Token abc"), "missing header: {}", hs.lines().next().unwrap_or(""));
            assert!(hs.contains("filename=\"shot.png\""), "missing multipart filename");
            assert!(hs.contains("multipart/form-data; boundary="), "not multipart");
            let body = br#"{"data":{"link":"https://example.test/i/abc"}}"#;
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.write_all(body);
            let _ = stream.flush();
        });
        let dest = UploadDestination {
            id: "t".into(),
            name: "test".into(),
            enabled: true,
            kind: UploadKind::Http {
                url: format!("http://{addr}/upload"),
                method: "POST".into(),
                field: "file".into(),
                headers: vec![("Authorization".into(), "Token abc".into())],
                response_path: "data.link".into(),
                response_header: String::new(),
            },
        };
        let paths = Paths::detect();
        let cfg = Config::default();
        let url = upload_image(&cfg, &paths, &dest, "shot.png", b"IMAGEDATA", None).unwrap();
        assert_eq!(url, "https://example.test/i/abc");
        handle.join().unwrap();
    }
}

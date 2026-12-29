//! Upload destinations: local/network folder, Imgur (client ID) and fully
//! configurable HTTP endpoints. HTTP uploads use POST multipart or raw PUT
//! through the system WinHTTP stack (HTTPS via Windows Schannel, system proxy
//! and system certificate store), so no TLS library ships in the exe.

use crate::config::{Config, Paths, UploadDestination, UploadKind};
use crate::util::json_path;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::*;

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

// ---- WinHTTP ----------------------------------------------------------------

/// Owned WinHTTP handle (session, connection or request).
struct WinHttp(*mut core::ffi::c_void);

impl Drop for WinHttp {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn http_err(what: &str) -> String {
    format!("{what}: {}", windows::core::Error::from_win32())
}

struct UrlParts {
    secure: bool,
    host: String,
    port: u16,
    path: String,
}

/// Split an http(s) URL into scheme, host, port and request target.
fn parse_url(url: &str) -> Result<UrlParts, String> {
    let trimmed = url.trim();
    let (rest, secure) = if let Some(r) = trimmed.strip_prefix("https://") {
        (r, true)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (r, false)
    } else {
        return Err(format!("Unsupported URL (use http:// or https://): {trimmed}"));
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    // Drop any userinfo part; credentials belong in headers.
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let close = v6.find(']').ok_or_else(|| format!("Invalid URL host: {trimmed}"))?;
        let after = &v6[close + 1..];
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| format!("Invalid URL port: {trimmed}"))?,
            None if after.is_empty() => default_port(secure),
            None => return Err(format!("Invalid URL host: {trimmed}")),
        };
        (v6[..close].to_string(), port)
    } else if let Some(i) = authority.rfind(':') {
        let port = authority[i + 1..].parse::<u16>().map_err(|_| format!("Invalid URL port: {trimmed}"))?;
        (authority[..i].to_string(), port)
    } else {
        (authority.to_string(), default_port(secure))
    };
    if host.is_empty() {
        return Err(format!("Upload URL has no host: {trimmed}"));
    }
    let tail = tail.split('#').next().unwrap_or("");
    let path = if tail.is_empty() {
        "/".to_string()
    } else if tail.starts_with('/') {
        tail.to_string()
    } else {
        format!("/{tail}")
    };
    Ok(UrlParts { secure, host, port, path })
}

fn default_port(secure: bool) -> u16 {
    if secure {
        INTERNET_DEFAULT_HTTPS_PORT
    } else {
        INTERNET_DEFAULT_HTTP_PORT
    }
}

/// Strip CR/LF so a value cannot inject extra header lines.
fn header_safe(s: &str) -> String {
    s.chars().filter(|c| *c != '\r' && *c != '\n').collect()
}

/// Read at most `max` bytes from the response body.
unsafe fn read_body(h: &WinHttp, max: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    while out.len() < max {
        let want = buf.len().min(max - out.len()) as u32;
        let mut got = 0u32;
        if let Err(e) = WinHttpReadData(h.0, buf.as_mut_ptr() as *mut core::ffi::c_void, want, &mut got) {
            return Err(format!("Read response: {e}"));
        }
        if got == 0 {
            break;
        }
        out.extend_from_slice(&buf[..got as usize]);
    }
    Ok(out)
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
        finish_request("PUT", url, mime, bytes, headers, response_path, response_header)
    } else {
        let body = build_multipart(&boundary, &sanitize_field(field), &file_name, mime, bytes);
        let ct = format!("multipart/form-data; boundary={boundary}");
        finish_request("POST", url, &ct, &body, headers, response_path, response_header)
    }
}

fn finish_request(
    method: &str,
    url: &str,
    content_type: &str,
    body: &[u8],
    headers: &[(String, String)],
    response_path: &str,
    response_header: &str,
) -> Result<String, String> {
    let parts = parse_url(url)?;
    let mut head = format!("Content-Type: {}\r\nContent-Length: {}\r\n", header_safe(content_type), body.len());
    for (k, v) in headers {
        let k = k.trim();
        if !k.is_empty() {
            head.push_str(&format!("{}: {}\r\n", header_safe(k), header_safe(v)));
        }
    }
    let header_val: Option<String>;
    let text: String;
    unsafe {
        let agent = wide("RustSnip");
        let session = WinHttp(WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(http_err("Open internet session"));
        }
        let _ = WinHttpSetTimeouts(session.0, 5000, 15000, 30000, 30000);
        let host = wide(&parts.host);
        let conn = WinHttp(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), parts.port, 0));
        if conn.0.is_null() {
            return Err(http_err("Connect"));
        }
        let verb = wide(method);
        let target = wide(&parts.path);
        let flags = if parts.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let req = WinHttp(WinHttpOpenRequest(
            conn.0,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ));
        if req.0.is_null() {
            return Err(http_err("Open request"));
        }
        // Follow redirects like a browser, but never downgrade https to http.
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        let _ = WinHttpSetOption(
            Some(req.0 as *const core::ffi::c_void),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(std::slice::from_raw_parts(&policy as *const u32 as *const u8, 4)),
        );
        let hw: Vec<u16> = head.encode_utf16().collect();
        WinHttpAddRequestHeaders(req.0, &hw, WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE)
            .map_err(|e| format!("Request header: {e}"))?;
        let body_ptr = if body.is_empty() { None } else { Some(body.as_ptr() as *const core::ffi::c_void) };
        WinHttpSendRequest(req.0, None, body_ptr, body.len() as u32, body.len() as u32, 0)
            .map_err(|e| format!("Network error: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| format!("Network error: {e}"))?;
        let mut status = 0u32;
        let mut len = 4u32;
        let ok = WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut core::ffi::c_void),
            &mut len,
            std::ptr::null_mut(),
        );
        if ok.is_err() || !(200..300).contains(&status) {
            if status == 0 {
                return Err(http_err("Read HTTP status"));
            }
            let raw = read_body(&req, 8 * 1024).unwrap_or_default();
            let err_text = String::from_utf8_lossy(&raw);
            let short: String = err_text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
            return Err(format!(
                "Server returned HTTP {status}{}",
                if short.is_empty() { String::new() } else { format!(": {short}") }
            ));
        }
        let mut hv = None;
        if !response_header.trim().is_empty() {
            let name = wide(response_header.trim());
            let mut buf = vec![0u16; 2048];
            let mut blen = (buf.len() * 2) as u32;
            let r = WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_CUSTOM,
                PCWSTR(name.as_ptr()),
                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                &mut blen,
                std::ptr::null_mut(),
            );
            if r.is_ok() {
                let n = ((blen as usize) / 2).min(buf.len());
                let v = String::from_utf16_lossy(&buf[..n]);
                let v = v.trim_matches(|c: char| c == '\0' || c.is_whitespace());
                if !v.is_empty() {
                    hv = Some(v.to_string());
                }
            }
        }
        let raw = read_body(&req, 4 * 1024 * 1024)?;
        header_val = hv;
        text = String::from_utf8_lossy(&raw).to_string();
    }
    if let Some(v) = header_val {
        return Ok(v);
    }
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
    use std::time::Duration;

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
    fn url_parts_split_scheme_host_port_and_target() {
        let u = parse_url("https://api.imgur.com/3/image").unwrap();
        assert!(u.secure && u.host == "api.imgur.com" && u.port == 443 && u.path == "/3/image");
        let u = parse_url("http://127.0.0.1:8080/upload?x=1#frag").unwrap();
        assert!(!u.secure && u.host == "127.0.0.1" && u.port == 8080 && u.path == "/upload?x=1");
        let u = parse_url("http://example.test").unwrap();
        assert!(u.port == 80 && u.path == "/");
        let u = parse_url("http://example.test?q=1").unwrap();
        assert_eq!(u.path, "/?q=1");
        let u = parse_url("http://[::1]:9000/up").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("::1", 9000, "/up"));
        let u = parse_url("https://user:pw@host.test/p").unwrap();
        assert_eq!((u.host.as_str(), u.port), ("host.test", 443));
        assert!(parse_url("ftp://host/x").is_err());
        assert!(parse_url("https:///nohost").is_err());
        assert!(parse_url("http://host:99999/").is_err());
        assert_eq!(header_safe("a\r\nX: b"), "aX: b");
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

    #[test]
    fn http_error_status_reports_short_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut tmp = [0u8; 4096];
            stream.set_read_timeout(Some(Duration::from_millis(300))).ok();
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            let body = b"{\"error\":\"bad\"}\n";
            let resp = format!("HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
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
                response_header: String::new(),
            },
        };
        let cfg = Config::default();
        let err = upload_image(&cfg, &Paths::detect(), &dest, "shot.png", b"X", None).unwrap_err();
        assert!(err.contains("HTTP 403") && err.contains("bad"), "unexpected error: {err}");
        handle.join().unwrap();
    }

    #[test]
    fn response_header_is_returned_when_present() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut tmp = [0u8; 4096];
            stream.set_read_timeout(Some(Duration::from_millis(300))).ok();
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            let resp = b"HTTP/1.1 201 Created\r\nX-Url: https://files.test/a.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp);
            let _ = stream.flush();
        });
        let dest = UploadDestination {
            id: "t".into(),
            name: "test".into(),
            enabled: true,
            kind: UploadKind::Http {
                url: format!("http://{addr}/up"),
                method: "PUT".into(),
                field: String::new(),
                headers: vec![],
                response_path: String::new(),
                response_header: "X-Url".into(),
            },
        };
        let cfg = Config::default();
        let url = upload_image(&cfg, &Paths::detect(), &dest, "shot.png", b"DATA", None).unwrap();
        assert_eq!(url, "https://files.test/a.png");
        handle.join().unwrap();
    }
}

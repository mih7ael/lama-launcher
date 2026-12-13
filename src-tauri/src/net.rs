//! Minimal HTTPS GET client on top of WinHTTP (part of Windows: system TLS,
//! proxy settings and certificate store, no extra libraries).
//!
//! Only used to download game artwork. Requests are restricted to a fixed
//! list of artwork hosts, have short timeouts and a size limit, and never
//! send cookies or user data.

use crate::error::{AppError, AppResult};
use std::ffi::c_void;
use windows_sys::Win32::Networking::WinHttp::*;

/// Hosts LAMA may download from.
fn host_allowed(host: &str) -> bool {
    const EXACT: &[&str] = &[
        "store.steampowered.com",
        "api.steampowered.com",
        "cdn.cloudflare.steamstatic.com",
        "cdn.akamai.steamstatic.com",
        "shared.akamai.steamstatic.com",
        "shared.cloudflare.steamstatic.com",
        "api.gog.com",
        "images.gog-statics.com",
        "cdn2.unrealengine.com",
    ];
    let h = host.to_ascii_lowercase();
    EXACT.contains(&h.as_str()) || h.ends_with(".epicgames.com")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Split `https://host/path?query` into host and path+query.
fn split_url(url: &str) -> AppResult<(String, String)> {
    let rest = url.strip_prefix("https://").ok_or_else(|| AppError::new(tr!("Only HTTPS downloads are allowed.")))?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host.is_empty() || host.contains(['@', ':', ' ']) || !host_allowed(host) {
        return Err(AppError::new(tr!("Downloads from {host} are not allowed.", host = host)));
    }
    if path.chars().any(|c| c.is_control() || c == ' ') {
        return Err(AppError::new(tr!("Invalid download address.")));
    }
    Ok((host.to_string(), path.to_string()))
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn check(h: *mut c_void, what: &str) -> AppResult<Handle> {
    if h.is_null() {
        Err(AppError::new(tr!("Network error ({what}).", what = what)))
    } else {
        Ok(Handle(h))
    }
}

/// Download `url`. Returns `Ok(None)` for 404/410 (resource does not exist).
pub fn get(url: &str, max_bytes: usize) -> AppResult<Option<Vec<u8>>> {
    let (host, path) = split_url(url)?;
    unsafe {
        let agent = wide("LAMA-LAUNCHER/1.0");
        let session = check(
            WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0),
            "open",
        )?;
        WinHttpSetTimeouts(session.0, 5_000, 8_000, 8_000, 15_000);
        let host_w = wide(&host);
        let connect = check(WinHttpConnect(session.0, host_w.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT as u16, 0), "connect")?;
        let verb = wide("GET");
        let path_w = wide(&path);
        let request = check(
            WinHttpOpenRequest(
                connect.0,
                verb.as_ptr(),
                path_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ),
            "request",
        )?;
        // No cookies and no automatic credentials.
        let mut no_cookies: u32 = WINHTTP_DISABLE_COOKIES;
        WinHttpSetOption(request.0, WINHTTP_OPTION_DISABLE_FEATURE, &mut no_cookies as *mut u32 as *mut c_void, 4);
        if WinHttpSendRequest(request.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0
        {
            return Err(AppError::new(tr!("Network error (no response).")));
        }
        let mut status: u32 = 0;
        let mut len: u32 = 4;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
        );
        if status == 404 || status == 410 {
            return Ok(None);
        }
        if status != 200 {
            return Err(AppError::new(tr!("Download failed (HTTP {status}).", status = status)));
        }
        let mut body = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(request.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut read) == 0 {
                return Err(AppError::new(tr!("Network error (read).")));
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
            if body.len() > max_bytes {
                return Err(AppError::new(tr!("Download is larger than expected.")));
            }
        }
        Ok(Some(body))
    }
}

/// Percent-encode a query value.
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_allowed_https_hosts() {
        assert!(split_url("https://cdn1.epicgames.com/item/fn/x").is_ok());
        assert!(split_url("https://api.gog.com/v2/games/1").is_ok());
        assert!(split_url("http://api.gog.com/v2/games/1").is_err());
        assert!(split_url("https://evil.example.com/x").is_err());
        assert!(split_url("https://api.gog.com@evil.com/x").is_err());
        assert!(split_url("https://epicgames.com.evil.com/x").is_err());
        assert_eq!(encode("Grand Theft Auto V"), "Grand%20Theft%20Auto%20V");
    }
}

//! Built-in GitHub Releases auto-updater for DualSense Bridge (zero external crates).
//! Uses Windows native `winhttp.dll` (TLS 1.2/1.3, automatic HTTPS redirect handling)
//! to check `weristvlad/DualSenseBridge` releases, compare SemVer against `CARGO_PKG_VERSION`,
//! download `DualSenseBridge-Setup-x64.exe` with live progress, and launch in-place update.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use std::path::PathBuf;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO: &str = "weristvlad/DualSenseBridge";
pub const RELEASES_PAGE_URL: &str = "https://github.com/weristvlad/DualSenseBridge/releases";

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub html_url: String,
    pub notes: String,
    pub installer_name: Option<String>,
    pub installer_url: Option<String>,
    pub installer_size: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum UpdateCheckOutcome {
    UpToDate {
        current: String,
        latest: String,
    },
    UpdateAvailable {
        current: String,
        release: ReleaseInfo,
    },
    NoReleasesYet {
        current: String,
    },
}

/// Parses a SemVer string like `"0.1.0"`, `"v0.2.1"`, or `"v1.0.0-beta.1"` into `(major, minor, patch, is_prerelease)`.
pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32, bool)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    // Strip build metadata (`+...`) first so `"1.0.0+build-1"` is NOT treated as a prerelease
    let no_build = trimmed.split_once('+').map(|(c, _)| c).unwrap_or(trimmed);
    let (core, is_pre) = match no_build.split_once('-') {
        Some((c, pre)) => (c, !pre.is_empty()),
        None => (no_build, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch, is_pre))
}

/// Returns `true` if `latest` is strictly newer than `current` according to SemVer.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let (Some(cur), Some(lat)) = (parse_semver(current), parse_semver(latest)) else {
        return false;
    };
    let cur_num = (cur.0, cur.1, cur.2);
    let lat_num = (lat.0, lat.1, lat.2);
    if lat_num != cur_num {
        return lat_num > cur_num;
    }
    // Same numeric version: stable release is newer than a pre-release
    cur.3 && !lat.3
}

/// Validates that a download URL belongs strictly to GitHub over HTTPS.
pub fn is_trusted_github_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://api.github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

/// Extracts a JSON string value for `"key": "..."` starting at or after `from_idx` (handles `\"`, `\\`, `\n`, `\r`).
fn extract_json_string(json: &str, key: &str, from_idx: usize) -> Option<(String, usize)> {
    let needle = format!("\"{key}\"");
    let bytes = json.as_bytes();
    let mut search_pos = from_idx;
    while let Some(rel) = json[search_pos..].find(&needle) {
        let key_start = search_pos + rel;
        let mut i = key_start + needle.len();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b':' {
            search_pos = key_start + needle.len();
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            search_pos = i;
            continue;
        }
        i += 1;
        let mut out = String::new();
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1;
                match bytes[i] {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' if i + 4 < bytes.len() => {
                        if let Ok(hex_s) = std::str::from_utf8(&bytes[i + 1..i + 5]) {
                            if let Ok(cp) = u32::from_str_radix(hex_s, 16) {
                                if let Some(ch) = char::from_u32(cp) {
                                    out.push(ch);
                                }
                                i += 4;
                            }
                        }
                    }
                    other => out.push(other as char),
                }
                i += 1;
                continue;
            }
            if b == b'"' {
                return Some((out, i + 1));
            }
            // Copy UTF-8 char intact
            let ch = json[i..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
        return None;
    }
    None
}

/// Extracts an unsigned integer value for `"key": 12345` starting at or after `from_idx`.
fn extract_json_u64(json: &str, key: &str, from_idx: usize) -> Option<u64> {
    let needle = format!("\"{key}\"");
    let bytes = json.as_bytes();
    let mut search_pos = from_idx;
    while let Some(rel) = json[search_pos..].find(&needle) {
        let key_start = search_pos + rel;
        let mut i = key_start + needle.len();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b':' {
            search_pos = key_start + needle.len();
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let num_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i > num_start {
            return json[num_start..i].parse::<u64>().ok();
        }
        search_pos = i;
    }
    None
}

/// Parses GitHub `/repos/<owner>/<repo>/releases/latest` JSON into `ReleaseInfo`.
pub fn parse_github_release_json(json: &str) -> Result<ReleaseInfo, String> {
    let (tag_name, _) = extract_json_string(json, "tag_name", 0)
        .ok_or_else(|| "GitHub release JSON missing tag_name".to_string())?;
    let version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let html_url = extract_json_string(json, "html_url", 0)
        .map(|(s, _)| s)
        .unwrap_or_else(|| RELEASES_PAGE_URL.to_string());
    let notes = extract_json_string(json, "body", 0)
        .map(|(s, _)| s)
        .unwrap_or_default();

    // Scan `"assets": [...]` for `DualSenseBridge-Setup-x64.exe` (or any `.exe` setup asset)
    let mut installer_name: Option<String> = None;
    let mut installer_url: Option<String> = None;
    let mut installer_size: u64 = 0;

    if let Some(assets_pos) = json.find("\"assets\"") {
        let mut cursor = assets_pos;
        while let Some((dl_url, next_pos)) =
            extract_json_string(json, "browser_download_url", cursor)
        {
            // Look back within this asset's slice (`cursor..next_pos`) capped to ~4 KB so `"name"`
            // never bleeds from a preceding asset object
            let mut win_start = next_pos.saturating_sub(4096).max(cursor);
            while win_start > cursor && !json.is_char_boundary(win_start) {
                win_start -= 1;
            }
            let window = &json[win_start..next_pos];
            // Find the last `"name"` in this asset object before `browser_download_url`
            let mut last_name: Option<String> = None;
            let mut scan = 0usize;
            while let Some((n, np)) = extract_json_string(window, "name", scan) {
                last_name = Some(n);
                scan = np;
            }
            let size = window
                .rfind("\"size\"")
                .and_then(|sp| extract_json_u64(window, "size", sp))
                .unwrap_or(0);

            if let Some(name) = last_name {
                let lower = name.to_ascii_lowercase();
                let is_exact = lower == "dualsensebridge-setup-x64.exe";
                let is_exe = lower.ends_with(".exe") && lower.contains("setup");
                if is_trusted_github_url(&dl_url) && (is_exact || (is_exe && installer_url.is_none()))
                {
                    installer_name = Some(name);
                    installer_url = Some(dl_url);
                    installer_size = size;
                    if is_exact {
                        break;
                    }
                }
            }
            cursor = next_pos;
        }
    }

    Ok(ReleaseInfo {
        tag_name,
        version,
        html_url,
        notes,
        installer_name,
        installer_url,
        installer_size,
    })
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStage {
    Downloading,
    LaunchingInstaller,
}

#[allow(dead_code)]
pub fn check_for_updates() -> Result<UpdateCheckOutcome, String> {
    imp::check_for_updates()
}

#[allow(dead_code)]
pub fn download_and_launch_installer<F>(
    release: &ReleaseInfo,
    hwnd_raw: usize,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: Fn(u64, u64, DownloadStage) -> bool,
{
    imp::download_and_launch_installer(release, hwnd_raw, on_progress)
}

#[allow(dead_code)]
pub fn open_url_in_browser(url: &str) {
    imp::open_url_in_browser(url);
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::{c_void, OsStr};
    use std::fs::File;
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    type Hinternet = *mut c_void;
    type Hwnd = *mut c_void;

    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x2000_0000;
    const WINHTTP_ADDREQ_FLAG_REPLACE: u32 = 0x8000_0000;
    const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const WINHTTP_OPTION_URL: u32 = 34;
    const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;
    const SW_HIDE: i32 = 0;
    const SW_SHOWNORMAL: i32 = 1;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            pszAgentW: *const u16,
            dwAccessType: u32,
            pszProxyW: *const u16,
            pszProxyBypassW: *const u16,
            dwFlags: u32,
        ) -> Hinternet;
        fn WinHttpSetTimeouts(
            hInternet: Hinternet,
            nResolveTimeout: i32,
            nConnectTimeout: i32,
            nSendTimeout: i32,
            nReceiveTimeout: i32,
        ) -> i32;
        fn WinHttpConnect(
            hSession: Hinternet,
            pswzServerName: *const u16,
            nServerPort: u16,
            dwReserved: u32,
        ) -> Hinternet;
        fn WinHttpOpenRequest(
            hConnect: Hinternet,
            pwszVerb: *const u16,
            pwszObjectName: *const u16,
            pwszVersion: *const u16,
            pwszReferrer: *const u16,
            ppwszAcceptTypes: *const *const u16,
            dwFlags: u32,
        ) -> Hinternet;
        fn WinHttpAddRequestHeaders(
            hRequest: Hinternet,
            lpszHeaders: *const u16,
            dwHeadersLength: u32,
            dwModifiers: u32,
        ) -> i32;
        fn WinHttpSendRequest(
            hRequest: Hinternet,
            lpszHeaders: *const u16,
            dwHeadersLength: u32,
            lpOptional: *mut c_void,
            dwOptionalLength: u32,
            dwTotalLength: u32,
            dwContext: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(hRequest: Hinternet, lpReserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            hRequest: Hinternet,
            dwInfoLevel: u32,
            pwszName: *const u16,
            lpBuffer: *mut c_void,
            lpdwBufferLength: *mut u32,
            lpdwIndex: *mut u32,
        ) -> i32;
        fn WinHttpQueryOption(
            hInternet: Hinternet,
            dwOption: u32,
            lpBuffer: *mut c_void,
            lpdwBufferLength: *mut u32,
        ) -> i32;
        fn WinHttpReadData(
            hRequest: Hinternet,
            lpBuffer: *mut c_void,
            dwNumberOfBytesToRead: u32,
            lpdwNumberOfBytesRead: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(hInternet: Hinternet) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: Hwnd,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut c_void,
        lp_id_list: *mut c_void,
        lp_class: *const u16,
        hkey_class: *mut c_void,
        dw_hot_key: u32,
        h_icon_or_monitor: *mut c_void,
        h_process: *mut c_void,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: Hwnd,
            lpOperation: *const u16,
            lpFile: *const u16,
            lpParameters: *const u16,
            lpDirectory: *const u16,
            nShowCmd: i32,
        ) -> isize;
        fn ShellExecuteExW(pExecInfo: *mut ShellExecuteInfoW) -> i32;
    }

    struct WinHttpHandle(Hinternet);
    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn wide_os(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn split_https_url(url: &str) -> Result<(String, String), String> {
        let rest = url
            .strip_prefix("https://")
            .ok_or_else(|| "Only HTTPS URLs are allowed".to_string())?;
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let host = rest[..end].to_string();
        let path = if end < rest.len() && rest.as_bytes()[end] == b'/' {
            rest[end..].to_string()
        } else if end < rest.len() {
            format!("/{}", &rest[end..])
        } else {
            "/".to_string()
        };
        Ok((host, path))
    }

    fn winhttp_get<F>(url: &str, accept: &str, mut on_chunk: F) -> Result<(u32, u64), String>
    where
        F: FnMut(&[u8], u64, u64) -> Result<(), String>,
    {
        if !is_trusted_github_url(url) {
            return Err("Untrusted update URL rejected.".into());
        }
        let (host, path) = split_https_url(url)?;
        let ua = wide(&format!("DualSenseBridge/{APP_VERSION}"));

        let session_raw = unsafe {
            let h = WinHttpOpen(
                ua.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            );
            if h.is_null() {
                WinHttpOpen(
                    ua.as_ptr(),
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    null(),
                    null(),
                    0,
                )
            } else {
                h
            }
        };
        if session_raw.is_null() {
            return Err(format!("WinHttpOpen failed ({})", unsafe { GetLastError() }));
        }
        let session = WinHttpHandle(session_raw);
        unsafe {
            let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 45_000);
        }

        let w_host = wide(&host);
        let conn_raw =
            unsafe { WinHttpConnect(session.0, w_host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0) };
        if conn_raw.is_null() {
            return Err(format!("WinHttpConnect failed ({})", unsafe { GetLastError() }));
        }
        let conn = WinHttpHandle(conn_raw);

        let w_verb = wide("GET");
        let w_path = wide(&path);
        let req_raw = unsafe {
            WinHttpOpenRequest(
                conn.0,
                w_verb.as_ptr(),
                w_path.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if req_raw.is_null() {
            return Err(format!("WinHttpOpenRequest failed ({})", unsafe {
                GetLastError()
            }));
        }
        let req = WinHttpHandle(req_raw);

        let hdrs = wide(&format!("Accept: {accept}\r\n"));
        unsafe {
            let _ = WinHttpAddRequestHeaders(
                req.0,
                hdrs.as_ptr(),
                u32::MAX,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
            if WinHttpSendRequest(req.0, null(), 0, null_mut(), 0, 0, 0) == 0 {
                return Err(format!("GitHub request failed (WinHTTP error {})", GetLastError()));
            }
            if WinHttpReceiveResponse(req.0, null_mut()) == 0 {
                return Err(format!(
                    "GitHub response failed (WinHTTP error {})",
                    GetLastError()
                ));
            }
        }

        // Verify final URL after any HTTPS redirects still belongs strictly to GitHub (fail-closed!)
        const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
        let mut final_url_bytes: u32 = 2048;
        let mut final_url_buf = vec![0u16; (final_url_bytes as usize) / 2];
        let mut got_final = unsafe {
            WinHttpQueryOption(
                req.0,
                WINHTTP_OPTION_URL,
                final_url_buf.as_mut_ptr() as *mut c_void,
                &mut final_url_bytes,
            ) != 0
        };
        if !got_final && unsafe { GetLastError() } == ERROR_INSUFFICIENT_BUFFER && final_url_bytes > 0 {
            final_url_buf.resize(((final_url_bytes as usize) + 1) / 2, 0);
            got_final = unsafe {
                WinHttpQueryOption(
                    req.0,
                    WINHTTP_OPTION_URL,
                    final_url_buf.as_mut_ptr() as *mut c_void,
                    &mut final_url_bytes,
                ) != 0
            };
        }
        if !got_final {
            return Err(format!(
                "Failed verifying HTTPS redirect URL (WinHTTP error {}).",
                unsafe { GetLastError() }
            ));
        }
        let units = ((final_url_bytes as usize) / 2).min(final_url_buf.len());
        let end = final_url_buf[..units]
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(units);
        let final_url = String::from_utf16_lossy(&final_url_buf[..end]);
        if !is_trusted_github_url(&final_url) {
            return Err("Untrusted HTTPS redirect target rejected.".into());
        }

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let got_status = unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                &mut status as *mut u32 as *mut c_void,
                &mut status_len,
                null_mut(),
            ) != 0
        };
        if !got_status {
            return Err(format!(
                "Failed reading HTTP status (WinHTTP error {})",
                unsafe { GetLastError() }
            ));
        }

        let mut content_len: u32 = 0;
        let mut cl_size = std::mem::size_of::<u32>() as u32;
        let has_cl = unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                &mut content_len as *mut u32 as *mut c_void,
                &mut cl_size,
                null_mut(),
            ) != 0
        };
        let total = if has_cl { content_len as u64 } else { 0 };

        if status != 200 {
            return Ok((status, total));
        }

        let mut buf = vec![0u8; 65536];
        let mut downloaded: u64 = 0;
        loop {
            let mut got: u32 = 0;
            let ok = unsafe {
                WinHttpReadData(
                    req.0,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut got,
                ) != 0
            };
            if !ok {
                return Err(format!(
                    "Download interrupted (WinHTTP error {})",
                    unsafe { GetLastError() }
                ));
            }
            if got == 0 {
                break;
            }
            downloaded += got as u64;
            on_chunk(&buf[..got as usize], downloaded, total)?;
        }

        if total > 0 && downloaded != total {
            return Err(format!(
                "Download truncated ({downloaded} / {total} bytes)."
            ));
        }

        Ok((status, downloaded))
    }

    pub fn check_for_updates() -> Result<UpdateCheckOutcome, String> {
        let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
        let mut body = Vec::<u8>::with_capacity(16384);
        let (status, _) = winhttp_get(&url, "application/vnd.github+json", |chunk, _, _| {
            if body.len() + chunk.len() > 2 * 1024 * 1024 {
                return Err("GitHub release metadata exceeded 2 MB limit".into());
            }
            body.extend_from_slice(chunk);
            Ok(())
        })?;

        if status == 404 {
            return Ok(UpdateCheckOutcome::NoReleasesYet {
                current: APP_VERSION.to_string(),
            });
        }
        if status == 403 {
            return Err("GitHub API rate limit reached — try again in a few minutes.".into());
        }
        if status != 200 {
            return Err(format!("GitHub returned HTTP {status}"));
        }

        let json = String::from_utf8_lossy(&body);
        let release = parse_github_release_json(&json)?;
        if is_newer_version(APP_VERSION, &release.version) {
            Ok(UpdateCheckOutcome::UpdateAvailable {
                current: APP_VERSION.to_string(),
                release,
            })
        } else {
            Ok(UpdateCheckOutcome::UpToDate {
                current: APP_VERSION.to_string(),
                latest: release.version,
            })
        }
    }

    pub fn download_and_launch_installer<F>(
        release: &ReleaseInfo,
        hwnd_raw: usize,
        on_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: Fn(u64, u64, DownloadStage) -> bool,
    {
        let Some(ref url) = release.installer_url else {
            open_url_in_browser(&release.html_url);
            return Err("Release has no setup .exe asset — opened GitHub release page instead.".into());
        };

        let safe_ver: String = release
            .version
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
            .collect();
        let pid = std::process::id();
        let dest = std::env::temp_dir().join(format!("DualSenseBridge-Setup-v{safe_ver}-{pid}.exe"));
        let mut file = File::create(&dest)
            .map_err(|e| format!("Failed creating temporary updater file: {e}"))?;

        let expected_total = release.installer_size;
        let mut magic = [0u8; 2];
        let mut magic_len = 0usize;

        let res = winhttp_get(url, "application/octet-stream", |chunk, dl, total| {
            if magic_len < 2 {
                let take = (2 - magic_len).min(chunk.len());
                magic[magic_len..magic_len + take].copy_from_slice(&chunk[..take]);
                magic_len += take;
            }
            file.write_all(chunk)
                .map_err(|e| format!("Failed writing updater file: {e}"))?;
            let eff_total = if total > 0 { total } else { expected_total };
            if !on_progress(dl, eff_total, DownloadStage::Downloading) {
                return Err("Update download cancelled.".into());
            }
            Ok(())
        });

        drop(file);
        let (status, bytes_written) = match res {
            Ok(ok) => ok,
            Err(e) => {
                let _ = std::fs::remove_file(&dest);
                return Err(e);
            }
        };

        let size_mismatch = expected_total > 0 && bytes_written != expected_total;
        if status != 200 || bytes_written < 256 * 1024 || &magic != b"MZ" || size_mismatch {
            let _ = std::fs::remove_file(&dest);
            return Err(format!(
                "Downloaded installer looks invalid or incomplete (HTTP {status}, {bytes_written} bytes, expected {expected_total})."
            ));
        }

        if !on_progress(bytes_written, bytes_written, DownloadStage::LaunchingInstaller) {
            let _ = std::fs::remove_file(&dest);
            return Err("Update cancelled before launch.".into());
        }

        let install_dir_str = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.display().to_string()))
            .map(|s| {
                let s = s.trim_start_matches(r"\\?\");
                let s = if s.len() > 3 { s.trim_end_matches('\\') } else { s };
                if s.ends_with('\\') {
                    format!("{s}\\")
                } else {
                    s.to_string()
                }
            })
            .filter(|s| !s.is_empty());
        let params_str = if let Some(ref idir) = install_dir_str {
            format!("--update --wait-pid {pid} --install-dir \"{idir}\"")
        } else {
            format!("--update --wait-pid {pid}")
        };

        const ERROR_CANCELLED: u32 = 1223;
        const ERROR_ACCESS_DENIED: u32 = 5;
        let verb = wide("open");
        let path_w = wide_os(dest.as_os_str());
        let params_w = wide(&params_str);
        let mut sei = ShellExecuteInfoW {
            cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
            f_mask: 0,
            hwnd: hwnd_raw as Hwnd,
            lp_verb: verb.as_ptr(),
            lp_file: path_w.as_ptr(),
            lp_parameters: params_w.as_ptr(),
            lp_directory: null(),
            n_show: SW_HIDE,
            h_inst_app: null_mut(),
            lp_id_list: null_mut(),
            lp_class: null(),
            hkey_class: null_mut(),
            dw_hot_key: 0,
            h_icon_or_monitor: null_mut(),
            h_process: null_mut(),
        };
        let launched = unsafe { ShellExecuteExW(&mut sei) != 0 };
        if !launched {
            let err = unsafe { GetLastError() };
            let _ = std::fs::remove_file(&dest);
            if err == ERROR_CANCELLED || err == ERROR_ACCESS_DENIED {
                return Err("Update elevation (UAC) was cancelled or denied.".into());
            }
            return Err(format!(
                "Failed launching silent updater (Win32 error {err})."
            ));
        }
        Ok(dest)
    }

    pub fn open_url_in_browser(url: &str) {
        if !is_trusted_github_url(url) {
            return;
        }
        let verb = wide("open");
        let url_w = wide(url);
        unsafe {
            let _ = ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                url_w.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn check_for_updates() -> Result<UpdateCheckOutcome, String> {
        Err("GitHub auto-updater is Windows-only.".into())
    }

    pub fn download_and_launch_installer<F>(
        _release: &ReleaseInfo,
        _hwnd_raw: usize,
        _on_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: Fn(u64, u64, DownloadStage) -> bool,
    {
        Err("GitHub auto-updater is Windows-only.".into())
    }

    pub fn open_url_in_browser(_url: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison() {
        assert_eq!(parse_semver("v0.1.0"), Some((0, 1, 0, false)));
        assert_eq!(parse_semver("0.2.1-beta"), Some((0, 2, 1, true)));
        assert_eq!(parse_semver("1.0.0+build-1"), Some((1, 0, 0, false)));
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.0", "1.0.0"));
        assert!(is_newer_version("0.2.0-rc1", "0.2.0"));
        assert!(!is_newer_version("0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
        assert!(!is_newer_version("0.2.0", "0.2.0-rc1"));
    }

    #[test]
    fn test_github_release_json_parser() {
        let sample = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/weristvlad/DualSenseBridge/releases/tag/v0.2.0",
            "body": "Fixes & improvements:\n- Better triggers \u2014 low latency\n- \u0420\u0443\u0441\u0441\u043a\u0438\u0439 + Tray",
            "assets": [
                {
                    "name": "SHA256SUMS.txt",
                    "size": 128,
                    "browser_download_url": "https://github.com/weristvlad/DualSenseBridge/releases/download/v0.2.0/SHA256SUMS.txt"
                },
                {
                    "name": "DualSenseBridge-Setup-x64.exe",
                    "size": 36700160,
                    "browser_download_url": "https://github.com/weristvlad/DualSenseBridge/releases/download/v0.2.0/DualSenseBridge-Setup-x64.exe"
                }
            ]
        }"#;
        let info = parse_github_release_json(sample).unwrap();
        assert_eq!(info.tag_name, "v0.2.0");
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.installer_name.as_deref(), Some("DualSenseBridge-Setup-x64.exe"));
        assert_eq!(info.installer_size, 36700160);
        assert!(info.installer_url.as_deref().unwrap().ends_with("DualSenseBridge-Setup-x64.exe"));
        assert!(info.notes.contains("Better triggers — low latency"));
        assert!(info.notes.contains("Русский"));
        assert!(is_newer_version("0.1.0", &info.version));
        assert!(is_newer_version(APP_VERSION, "99.0.0"));
    }
}

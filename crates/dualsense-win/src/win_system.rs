//! Windows OS integration: `usbip-win2` attach/detach, `HidHide` raw BT cloaking (so games
//! see ONE wired DualSense), 1ms multimedia timer + MMCSS `"Pro Audio"` real-time thread priority,
//! single-instance mutex, and Windows Startup Registry toggle.

use std::path::PathBuf;
use std::process::Command;

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct WindowsDependencyStatus {
    pub usbip_exe: Option<PathBuf>,
    pub hidhide_cli: Option<PathBuf>,
    pub opus_loaded: bool,
    pub opus_path: Option<String>,
}

impl WindowsDependencyStatus {
    pub fn probe() -> Self {
        let opus = crate::opus_dyn::probe_opus_status();
        let (opus_loaded, opus_path) = match opus {
            crate::opus_dyn::OpusLoadStatus::Loaded(p) => (true, Some(p)),
            crate::opus_dyn::OpusLoadStatus::Missing => (false, None),
        };
        Self {
            usbip_exe: find_usbip_exe(),
            hidhide_cli: find_hidhide_cli(),
            opus_loaded,
            opus_path,
        }
    }

    /// Probes `usbip-win2` and `HidHide` without re-invoking `LoadLibraryW`/`FreeLibrary` on `opus.dll`.
    pub fn probe_with_opus(opus_path: Option<String>) -> Self {
        Self {
            usbip_exe: find_usbip_exe(),
            hidhide_cli: find_hidhide_cli(),
            opus_loaded: opus_path.is_some(),
            opus_path,
        }
    }
}

pub fn find_usbip_exe() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from(r"C:\Program Files\USBip\usbip.exe"),
        PathBuf::from(r"C:\Program Files\usbip-win2\usbip.exe"),
        PathBuf::from(r"C:\Program Files (x86)\USBip\usbip.exe"),
    ];
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(PathBuf::from(&pf).join("USBip").join("usbip.exe"));
        candidates.push(PathBuf::from(&pf).join("usbip-win2").join("usbip.exe"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("usbip.exe"));
        }
    }
    for p in candidates {
        if p.is_file() {
            return Some(p);
        }
    }
    find_in_path("usbip.exe")
}

pub fn find_hidhide_cli() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from(r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe"),
        PathBuf::from(r"C:\Program Files\Nefarius Software Solutions\HidHide\HidHideCLI.exe"),
    ];
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(
            PathBuf::from(&pf)
                .join("Nefarius Software Solutions")
                .join("HidHide")
                .join("x64")
                .join("HidHideCLI.exe"),
        );
    }
    for p in candidates {
        if p.is_file() {
            return Some(p);
        }
    }
    find_in_path("HidHideCLI.exe")
}

fn find_in_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(binary_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Result of running the elevated Windows driver auto-installer (`usbip-win2` / `HidHide`).
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct DriverInstallOutcome {
    pub usbip_installed: bool,
    pub hidhide_installed: bool,
    pub reboot_recommended: bool,
    pub message: String,
}

/// Generates the self-contained PowerShell auto-installer script for `usbip-win2` and `HidHide`.
#[allow(dead_code)]
pub fn build_driver_install_ps1(install_usbip: bool, install_hidhide: bool) -> String {
    let do_usbip = if install_usbip { "$true" } else { "$false" };
    let do_hidhide = if install_hidhide { "$true" } else { "$false" };
    format!(
        r#"$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$ProgressPreference = 'SilentlyContinue'

$InstallUsbip = {do_usbip}
$InstallHidHide = {do_hidhide}
$TempDir = Join-Path $env:TEMP 'DualSenseBridge-Installer'
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

$Headers = @{{
    'Accept'     = 'application/vnd.github+json'
    'User-Agent' = 'DualSenseBridge-Windows-Installer'
}}

$RebootRequired = $false
$Failed = $false

function Get-LatestGitHubAsset([string]$Repo, [string]$Pattern) {{
    $rel = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers $Headers
    $asset = $rel.assets | Where-Object {{ $_.name -like $Pattern -and $_.name -notlike '*debug*' }} | Select-Object -First 1
    if (-not $asset) {{
        $asset = $rel.assets | Where-Object {{ $_.name -like $Pattern }} | Select-Object -First 1
    }}
    return $asset
}}

Write-Host '=== DualSenseBridge Driver Auto-Installer ===' -ForegroundColor Cyan

if ($InstallUsbip) {{
    try {{
        $archPattern = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') {{ '*arm64*.exe' }} else {{ '*x64*.exe' }}
        Write-Host '[1/2] Fetching latest signed usbip-win2 release from GitHub...' -ForegroundColor Cyan
        $asset = Get-LatestGitHubAsset 'vadimgrn/usbip-win2' $archPattern
        if (-not $asset) {{ throw "No matching usbip-win2 installer asset ($archPattern) found." }}
        $outExe = Join-Path $TempDir $asset.name
        Write-Host "      Downloading $($asset.name)..." -ForegroundColor Gray
        Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $outExe -Headers $Headers -UseBasicParsing
        Write-Host '      Installing usbip-win2 virtual USB driver (silent Inno Setup)...' -ForegroundColor Cyan
        $p = Start-Process -FilePath $outExe -ArgumentList '/SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
        if ($p.ExitCode -eq 0 -or $p.ExitCode -eq 3010) {{
            Write-Host '[OK]  usbip-win2 installed successfully!' -ForegroundColor Green
            $RebootRequired = $true
        }} else {{
            throw "usbip-win2 installer exited with code $($p.ExitCode)"
        }}
    }} catch {{
        Write-Host "[ERR] usbip-win2 install failed: $($_.Exception.Message)" -ForegroundColor Red
        $Failed = $true
    }}
}}

if ($InstallHidHide) {{
    try {{
        Write-Host '[2/2] Installing Nefarius HidHide (prevents double controller in games)...' -ForegroundColor Cyan
        $installedViaWinget = $false
        if (Get-Command winget -ErrorAction SilentlyContinue) {{
            Write-Host '      Trying winget install Nefarius.HidHide...' -ForegroundColor Gray
            $wp = Start-Process -FilePath 'winget' -ArgumentList 'install --id Nefarius.HidHide --exact --silent --accept-package-agreements --accept-source-agreements' -Wait -PassThru -NoNewWindow
            $hhCli = Join-Path $env:ProgramFiles 'Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe'
            if (($wp.ExitCode -eq 0 -or $wp.ExitCode -eq 3010) -and (Test-Path $hhCli)) {{
                $installedViaWinget = $true
                $RebootRequired = $true
                Write-Host '[OK]  HidHide installed via winget!' -ForegroundColor Green
            }}
        }}
        if (-not $installedViaWinget) {{
            Write-Host '      Downloading latest HidHide release from GitHub...' -ForegroundColor Gray
            $asset = Get-LatestGitHubAsset 'nefarius/HidHide' '*x64*.exe'
            if (-not $asset) {{ $asset = Get-LatestGitHubAsset 'nefarius/HidHide' '*.msi' }}
            if (-not $asset) {{ throw 'No matching HidHide installer asset found.' }}
            $outFile = Join-Path $TempDir $asset.name
            Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $outFile -Headers $Headers -UseBasicParsing
            if ($outFile -like '*.msi') {{
                $hp = Start-Process -FilePath 'msiexec.exe' -ArgumentList "/i `"$outFile`" /qn /norestart" -Wait -PassThru
            }} else {{
                $hp = Start-Process -FilePath $outFile -ArgumentList '/exenoui /qn /norestart' -Wait -PassThru
            }}
            if ($hp.ExitCode -eq 0 -or $hp.ExitCode -eq 3010) {{
                Write-Host '[OK]  HidHide installed successfully!' -ForegroundColor Green
                $RebootRequired = $true
            }} else {{
                throw "HidHide installer exited with code $($hp.ExitCode)"
            }}
        }}
    }} catch {{
        Write-Host "[ERR] HidHide install failed: $($_.Exception.Message)" -ForegroundColor Red
        $Failed = $true
    }}
}}

Remove-Item -Recurse -Force $TempDir -ErrorAction SilentlyContinue

if ($Failed) {{
    Write-Host "`nOne or more installers failed. Closing in 5 seconds..." -ForegroundColor Red
    Start-Sleep -Seconds 5
    exit 1
}}

if ($RebootRequired) {{
    Write-Host "`nDrivers installed! Please reboot Windows once so usbip-win2 & HidHide kernel drivers activate." -ForegroundColor Yellow
    Start-Sleep -Seconds 3
    exit 3010
}}

exit 0
"#
    )
}

/// Runs `usbip.exe attach -r 127.0.0.1 -b <bus_id>` (with `--tcp-port` when port != 3240).
pub fn usbip_attach(port: u16, bus_id: &str) -> Result<String, String> {
    let exe = find_usbip_exe().ok_or_else(|| {
        "usbip-win2 not installed (click 'Install Drivers' on the Main tab)".to_string()
    })?;

    let mut cmd = Command::new(&exe);
    if port != 3240 {
        cmd.arg("--tcp-port").arg(port.to_string());
    }
    cmd.arg("attach").arg("-r").arg("127.0.0.1").arg("-b").arg(bus_id);
    hide_console_window(&mut cmd);

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to execute usbip.exe: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .trim()
    .to_string();

    if out.status.success() {
        Ok(if text.is_empty() {
            format!("Attached virtual DualSense ({bus_id})")
        } else {
            text
        })
    } else {
        Err(if text.is_empty() {
            format!("usbip.exe exited with {}", out.status)
        } else {
            text
        })
    }
}

/// Checks whether `bt_instance_id` is already hidden, cloaking is ON, AND `DualSenseBridge.exe` is whitelisted in HidHide.
pub fn is_bt_cloaked_in_hidhide(bt_instance_id: &str) -> bool {
    if bt_instance_id.trim().is_empty() {
        return false;
    }
    let Some(cli) = find_hidhide_cli() else {
        return false;
    };
    let mut cmd = Command::new(&cli);
    cmd.arg("--dev-list");
    hide_console_window(&mut cmd);
    let Ok(out) = cmd.output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let list_txt = String::from_utf8_lossy(&out.stdout).to_ascii_uppercase();
    if !list_txt.contains(&bt_instance_id.to_ascii_uppercase()) {
        return false;
    }
    // Verify cloak is actually active
    let mut cmd2 = Command::new(&cli);
    cmd2.arg("--cloak-state");
    hide_console_window(&mut cmd2);
    let Ok(out2) = cmd2.output() else {
        return false;
    };
    if !out2.status.success() {
        return false;
    }
    let st = String::from_utf8_lossy(&out2.stdout).to_ascii_lowercase();
    if st.contains("off") || st.contains("false") || (!st.contains("on") && !st.contains("true")) {
        return false;
    }
    // Verify our own executable is registered in HidHide's application whitelist (full drive-less NT path match)
    let Ok(self_exe) = std::env::current_exe() else {
        return false;
    };
    let mut cmd3 = Command::new(&cli);
    cmd3.arg("--app-list");
    hide_console_window(&mut cmd3);
    let Ok(out3) = cmd3.output() else {
        return false;
    };
    if !out3.status.success() {
        return false;
    }
    let apps = String::from_utf8_lossy(&out3.stdout).to_ascii_uppercase();
    let full_upper = self_exe
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_ascii_uppercase();
    let driveless = if full_upper.len() > 2 && full_upper.as_bytes()[1] == b':' {
        &full_upper[2..]
    } else {
        full_upper.as_str()
    };
    if !driveless.is_empty() && !apps.lines().any(|line| {
        let l = line.trim().trim_matches('"');
        l.ends_with(driveless) || l == full_upper
    }) {
        return false;
    }
    true
}

/// Whitelists our own `DualSenseBridge.exe` in HidHide and hides the raw Bluetooth HID instance
/// from Steam / Windows GameInput / games so they ONLY see our virtual wired DualSense!
pub fn hidhide_cloak_bt_device(bt_instance_id: &str) -> Result<String, String> {
    let cli = find_hidhide_cli().ok_or_else(|| {
        "HidHide not installed (optional, recommended so games & Steam only see 1 DualSense)"
            .to_string()
    })?;
    if is_bt_cloaked_in_hidhide(bt_instance_id) {
        return Ok(format!("HidHide active: raw BT HID cloaked ({bt_instance_id})"));
    }
    let self_exe = std::env::current_exe()
        .map_err(|e| format!("current_exe failed: {e}"))?
        .display()
        .to_string();

    run_hidhide(&cli, &["--app-reg", &self_exe])?;
    run_hidhide(&cli, &["--dev-hide", bt_instance_id])?;
    run_hidhide(&cli, &["--cloak-on"])?;
    Ok(format!("Cloaked raw BT HID ({bt_instance_id})"))
}

#[allow(dead_code)]
pub fn hidhide_uncloak_bt_device(bt_instance_id: &str) -> Result<String, String> {
    let cli = find_hidhide_cli().ok_or_else(|| "HidHide not installed".to_string())?;
    run_hidhide(&cli, &["--dev-unhide", bt_instance_id])?;
    Ok(format!("Uncloaked raw BT HID ({bt_instance_id})"))
}

fn run_hidhide(cli: &PathBuf, args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new(cli);
    cmd.args(args);
    hide_console_window(&mut cmd);
    let out = cmd
        .output()
        .map_err(|e| format!("HidHideCLI failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .trim()
        .to_string();
        Err(if msg.is_empty() {
            format!("HidHideCLI exited with {}", out.status)
        } else {
            msg
        })
    }
}

#[cfg(target_os = "windows")]
fn hide_console_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
fn hide_console_window(_cmd: &mut Command) {}

/// Guard that requests 1 ms Windows scheduler granularity (`timeBeginPeriod(1)`),
/// MMCSS `"Pro Audio"` thread boost, and `THREAD_PRIORITY_TIME_CRITICAL` for smooth BT audio/haptics.
pub struct RealtimeAudioGuard {
    #[cfg(target_os = "windows")]
    mmcss_handle: *mut std::ffi::c_void,
    #[cfg(target_os = "windows")]
    avrt_lib: *mut std::ffi::c_void,
    #[cfg(target_os = "windows")]
    revert_fn: Option<unsafe extern "system" fn(*mut std::ffi::c_void) -> i32>,
    #[cfg(target_os = "windows")]
    timer_period_set: bool,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn extract_run_exe_path(raw_val: &str) -> String {
    let trimmed = raw_val.trim();
    let exe_part = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        trimmed.split_whitespace().next().unwrap_or("")
    };
    exe_part.trim_start_matches(r"\\?\").to_ascii_lowercase()
}

#[cfg(target_os = "windows")]
mod win_rt {
    use super::*;
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;

    const THREAD_PRIORITY_HIGHEST: i32 = 2;
    const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
    const HKEY_CURRENT_USER: isize = -2147483647; // 0x80000001
    const KEY_SET_VALUE: u32 = 0x0002;
    const KEY_QUERY_VALUE: u32 = 0x0001;
    const REG_SZ: u32 = 1;
    const ERROR_ALREADY_EXISTS: u32 = 183;

    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(uPeriod: u32) -> u32;
        fn timeEndPeriod(uPeriod: u32) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentThread() -> *mut c_void;
        fn SetThreadPriority(hThread: *mut c_void, nPriority: i32) -> i32;
        fn SetProcessInformation(
            hProcess: *mut c_void,
            processInformationClass: u32,
            processInformation: *const c_void,
            processInformationSize: u32,
        ) -> i32;
        fn CreateWaitableTimerExW(
            lpTimerAttributes: *const c_void,
            lpTimerName: *const u16,
            dwFlags: u32,
            dwDesiredAccess: u32,
        ) -> *mut c_void;
        fn SetWaitableTimer(
            hTimer: *mut c_void,
            lpDueTime: *const i64,
            lPeriod: i32,
            pfnCompletionRoutine: *const c_void,
            lpArgToCompletionRoutine: *mut c_void,
            fResume: i32,
        ) -> i32;
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn FreeLibrary(h: *mut c_void) -> i32;
        fn GetProcAddress(h: *mut c_void, name: *const u8) -> *const c_void;
        fn CreateMutexW(sec: *const c_void, init_owner: i32, name: *const u16) -> *mut c_void;
        fn CloseHandle(h: *mut c_void) -> i32;
        fn GetLastError() -> u32;
        fn WaitForSingleObject(hHandle: *mut c_void, dwMilliseconds: u32) -> u32;
        fn GetExitCodeProcess(hProcess: *mut c_void, lpExitCode: *mut u32) -> i32;
    }

    #[repr(C)]
    struct ProcessPowerThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    /// Disables Windows 11 EcoQoS / background timer throttling (`IGNORE_TIMER_RESOLUTION`)
    /// so `timeBeginPeriod(1)` and 1 ms USB/BT timers stay sharp while games run fullscreen.
    pub fn disable_power_throttling() {
        const PROCESS_POWER_THROTTLING: u32 = 4;
        const POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
        const EXECUTION_SPEED: u32 = 0x1;
        const IGNORE_TIMER_RESOLUTION: u32 = 0x4;

        let state = ProcessPowerThrottlingState {
            version: POWER_THROTTLING_CURRENT_VERSION,
            control_mask: EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION,
            state_mask: 0, // explicitly disable throttling for both masks
        };
        unsafe {
            let _ = SetProcessInformation(
                GetCurrentProcess(),
                PROCESS_POWER_THROTTLING,
                &state as *const _ as *const c_void,
                std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            );
        }
    }

    /// Sub-millisecond Windows 10/11 high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`).
    pub struct HighResWaitTimer(*mut c_void);

    impl HighResWaitTimer {
        pub fn new() -> Self {
            const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x0000_0002;
            const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
            let h = unsafe {
                CreateWaitableTimerExW(
                    std::ptr::null(),
                    std::ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
            Self(h)
        }

        pub fn sleep_us(&self, us: u64) {
            if us == 0 {
                return;
            }
            if !self.0.is_null() {
                // Relative due time in 100-nanosecond intervals (negative = relative)
                let due_100ns = -((us as i64) * 10);
                let ok = unsafe {
                    SetWaitableTimer(
                        self.0,
                        &due_100ns,
                        0,
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        0,
                    ) != 0
                };
                if ok {
                    unsafe {
                        WaitForSingleObject(self.0, 0xFFFF_FFFF);
                    }
                    return;
                }
            }
            std::thread::sleep(std::time::Duration::from_micros(us));
        }
    }

    impl Drop for HighResWaitTimer {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut c_void,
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
        fn ShellExecuteExW(pExecInfo: *mut ShellExecuteInfoW) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            hKey: isize,
            subKey: *const u16,
            options: u32,
            sam: u32,
            result: *mut isize,
        ) -> i32;
        fn RegSetValueExW(
            hKey: isize,
            valName: *const u16,
            reserved: u32,
            valType: u32,
            data: *const u8,
            cbData: u32,
        ) -> i32;
        fn RegDeleteValueW(hKey: isize, valName: *const u16) -> i32;
        fn RegQueryValueExW(
            hKey: isize,
            valName: *const u16,
            reserved: *mut u32,
            valType: *mut u32,
            data: *mut u8,
            cbData: *mut u32,
        ) -> i32;
        fn RegCloseKey(hKey: isize) -> i32;
    }

    fn wide_nul(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Elevates the current thread to `THREAD_PRIORITY_HIGHEST` to minimize input/trigger scheduling jitter.
    pub fn set_current_thread_priority_highest() {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        }
    }

    impl RealtimeAudioGuard {
        pub fn enter() -> Self {
            disable_power_throttling();
            unsafe {
                let timer_period_set = timeBeginPeriod(1) == 0;
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);

                let avrt_name = wide_nul("avrt.dll");
                let avrt_lib = LoadLibraryW(avrt_name.as_ptr());
                let mut mmcss_handle: *mut c_void = std::ptr::null_mut();
                let mut revert_fn: Option<unsafe extern "system" fn(*mut c_void) -> i32> = None;

                if !avrt_lib.is_null() {
                    let p_set = GetProcAddress(avrt_lib, b"AvSetMmThreadCharacteristicsW\0".as_ptr());
                    let p_rev = GetProcAddress(avrt_lib, b"AvRevertMmThreadCharacteristics\0".as_ptr());
                    if !p_set.is_null() && !p_rev.is_null() {
                        let set_fn: unsafe extern "system" fn(*const u16, *mut u32) -> *mut c_void =
                            std::mem::transmute(p_set);
                        let rev_fn: unsafe extern "system" fn(*mut c_void) -> i32 =
                            std::mem::transmute(p_rev);
                        let task = wide_nul("Pro Audio");
                        let mut task_idx = 0u32;
                        mmcss_handle = set_fn(task.as_ptr(), &mut task_idx);
                        revert_fn = Some(rev_fn);
                    }
                }

                Self {
                    mmcss_handle,
                    avrt_lib,
                    revert_fn,
                    timer_period_set,
                }
            }
        }
    }

    impl Drop for RealtimeAudioGuard {
        fn drop(&mut self) {
            unsafe {
                if !self.mmcss_handle.is_null() {
                    if let Some(rev) = self.revert_fn {
                        rev(self.mmcss_handle);
                    }
                }
                if !self.avrt_lib.is_null() {
                    FreeLibrary(self.avrt_lib);
                }
                if self.timer_period_set {
                    timeEndPeriod(1);
                }
            }
        }
    }

    pub struct SingleInstanceGuard(*mut c_void);

    impl SingleInstanceGuard {
        pub fn acquire() -> Option<Self> {
            let name = wide_nul("Local\\DualSenseBridge_Windows_SingleInstance");
            let h = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
            if h.is_null() {
                return None;
            }
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe { CloseHandle(h) };
                return None;
            }
            Some(Self(h))
        }
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub fn set_start_with_windows(enable: bool) -> Result<(), String> {
        let exe_cmd = if enable {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            Some(format!("\"{}\" --minimized", exe.display()))
        } else {
            None
        };
        let subkey = wide_nul(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let val_name = wide_nul("DualSenseBridge");
        let mut hkey: isize = 0;
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) };
        if rc != 0 {
            return Err(format!("RegOpenKeyExW failed ({rc})"));
        }
        let res = if let Some(cmd_str) = exe_cmd {
            let w_val = wide_nul(&cmd_str);
            let byte_len = (w_val.len() * 2) as u32;
            let rc2 = unsafe {
                RegSetValueExW(
                    hkey,
                    val_name.as_ptr(),
                    0,
                    REG_SZ,
                    w_val.as_ptr() as *const u8,
                    byte_len,
                )
            };
            if rc2 == 0 { Ok(()) } else { Err(format!("RegSetValueExW failed ({rc2})")) }
        } else {
            let _ = unsafe { RegDeleteValueW(hkey, val_name.as_ptr()) };
            Ok(())
        };
        unsafe { RegCloseKey(hkey) };
        res
    }

    pub fn is_start_with_windows_enabled() -> bool {
        let Ok(self_exe) = std::env::current_exe() else {
            return false;
        };
        let expected = self_exe
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_ascii_lowercase();
        let subkey = wide_nul(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let val_name = wide_nul("DualSenseBridge");
        let mut hkey: isize = 0;
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_QUERY_VALUE, &mut hkey) } != 0 {
            return false;
        }
        let mut ty = 0u32;
        let mut buf = [0u16; 520];
        let mut cb = (buf.len() * 2) as u32;
        let ok = unsafe {
            RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                std::ptr::null_mut(),
                &mut ty,
                buf.as_mut_ptr() as *mut u8,
                &mut cb,
            ) == 0
        };
        unsafe { RegCloseKey(hkey) };
        if !ok || (ty != REG_SZ && ty != 2) || cb < 2 {
            return false;
        }
        let units = ((cb as usize) / 2).min(buf.len());
        let end = buf[..units].iter().position(|&c| c == 0).unwrap_or(units);
        let raw_val = String::from_utf16_lossy(&buf[..end]);
        let val_path = super::extract_run_exe_path(&raw_val);
        !val_path.is_empty() && val_path == expected
    }

    /// Launches an elevated (UAC `"runas"`) PowerShell installer to download and silently install
    /// `usbip-win2` and/or `HidHide` from their official GitHub releases / winget.
    pub fn install_windows_drivers(
        install_usbip: bool,
        install_hidhide: bool,
    ) -> Result<DriverInstallOutcome, String> {
        if !install_usbip && !install_hidhide {
            return Ok(DriverInstallOutcome {
                usbip_installed: find_usbip_exe().is_some(),
                hidhide_installed: find_hidhide_cli().is_some(),
                reboot_recommended: false,
                message: "usbip-win2 and HidHide are already installed.".into(),
            });
        }

        let pid = std::process::id();
        let script_path = std::env::temp_dir().join(format!("dsbridge-drivers-{pid}.ps1"));
        let script_body = build_driver_install_ps1(install_usbip, install_hidhide);
        std::fs::write(&script_path, script_body)
            .map_err(|e| format!("Failed to write temporary installer script: {e}"))?;

        let verb = wide_nul("runas");
        let file = wide_nul("powershell.exe");
        let params_str = format!(
            "-NoProfile -ExecutionPolicy Bypass -File \"{}\"",
            script_path.display()
        );
        let params = wide_nul(&params_str);

        const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
        const SW_SHOWNORMAL: i32 = 1;
        const INFINITE: u32 = 0xFFFF_FFFF;
        const ERROR_CANCELLED: u32 = 1223;

        let mut sei = ShellExecuteInfoW {
            cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
            f_mask: SEE_MASK_NOCLOSEPROCESS,
            hwnd: std::ptr::null_mut(),
            lp_verb: verb.as_ptr(),
            lp_file: file.as_ptr(),
            lp_parameters: params.as_ptr(),
            lp_directory: std::ptr::null(),
            n_show: SW_SHOWNORMAL,
            h_inst_app: std::ptr::null_mut(),
            lp_id_list: std::ptr::null_mut(),
            lp_class: std::ptr::null(),
            hkey_class: std::ptr::null_mut(),
            dw_hot_key: 0,
            h_icon_or_monitor: std::ptr::null_mut(),
            h_process: std::ptr::null_mut(),
        };

        let launched = unsafe { ShellExecuteExW(&mut sei) != 0 };
        if !launched {
            let err = unsafe { GetLastError() };
            let _ = std::fs::remove_file(&script_path);
            if err == ERROR_CANCELLED {
                return Err("Driver installation cancelled at UAC prompt.".into());
            }
            return Err(format!("Failed to launch elevated installer (Win32 error {err})."));
        }

        if sei.h_process.is_null() {
            let _ = std::fs::remove_file(&script_path);
            return Err("Elevated installer process handle was not returned by Windows.".into());
        }
        let mut exit_code: u32 = 0;
        unsafe {
            WaitForSingleObject(sei.h_process, INFINITE);
            GetExitCodeProcess(sei.h_process, &mut exit_code);
            CloseHandle(sei.h_process);
        }
        let _ = std::fs::remove_file(&script_path);

        let usbip_ok = find_usbip_exe().is_some();
        let hidhide_ok = find_hidhide_cli().is_some();
        if exit_code == 0 || exit_code == 3010 {
            let reboot = exit_code == 3010;
            let msg = if reboot {
                "Drivers installed! Please reboot Windows once to activate usbip-win2 & HidHide."
                    .to_string()
            } else {
                "Drivers installed successfully.".to_string()
            };
            Ok(DriverInstallOutcome {
                usbip_installed: usbip_ok,
                hidhide_installed: hidhide_ok,
                reboot_recommended: reboot,
                message: msg,
            })
        } else {
            Err(format!(
                "Driver installer finished with exit code {exit_code} (usbip={}, HidHide={}).",
                if usbip_ok { "OK" } else { "missing" },
                if hidhide_ok { "OK" } else { "missing" }
            ))
        }
    }

    fn run_elevated_ps1_hidden(script_name: &str, script: &str) -> Result<u32, String> {
        let pid = std::process::id();
        let script_path = std::env::temp_dir().join(format!("{script_name}-{pid}.ps1"));
        std::fs::write(&script_path, script)
            .map_err(|e| format!("Failed to write HidHide helper script: {e}"))?;

        let verb = wide_nul("runas");
        let file = wide_nul("powershell.exe");
        let params_str = format!(
            "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{}\"",
            script_path.display()
        );
        let params = wide_nul(&params_str);

        const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
        const SW_HIDE: i32 = 0;
        const INFINITE: u32 = 0xFFFF_FFFF;
        const ERROR_CANCELLED: u32 = 1223;

        let mut sei = ShellExecuteInfoW {
            cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
            f_mask: SEE_MASK_NOCLOSEPROCESS,
            hwnd: std::ptr::null_mut(),
            lp_verb: verb.as_ptr(),
            lp_file: file.as_ptr(),
            lp_parameters: params.as_ptr(),
            lp_directory: std::ptr::null(),
            n_show: SW_HIDE,
            h_inst_app: std::ptr::null_mut(),
            lp_id_list: std::ptr::null_mut(),
            lp_class: std::ptr::null(),
            hkey_class: std::ptr::null_mut(),
            dw_hot_key: 0,
            h_icon_or_monitor: std::ptr::null_mut(),
            h_process: std::ptr::null_mut(),
        };

        let launched = unsafe { ShellExecuteExW(&mut sei) != 0 };
        if !launched {
            let err = unsafe { GetLastError() };
            let _ = std::fs::remove_file(&script_path);
            if err == ERROR_CANCELLED {
                return Err("HidHide elevation cancelled at UAC prompt.".into());
            }
            return Err(format!("Failed to launch elevated HidHideCLI (Win32 error {err})."));
        }

        if sei.h_process.is_null() {
            let _ = std::fs::remove_file(&script_path);
            return Err("Elevated installer process handle was not returned by Windows.".into());
        }
        let mut exit_code: u32 = 0;
        unsafe {
            WaitForSingleObject(sei.h_process, INFINITE);
            GetExitCodeProcess(sei.h_process, &mut exit_code);
            CloseHandle(sei.h_process);
        }
        let _ = std::fs::remove_file(&script_path);
        Ok(exit_code)
    }

    /// Runs `HidHideCLI` elevated via UAC `"runas"` to whitelist `DualSenseBridge.exe` and cloak
    /// the raw Bluetooth DualSense HID instance so Steam/games never double-access the controller.
    #[allow(dead_code)]
    pub fn hidhide_cloak_bt_elevated(bt_instance_id: &str) -> Result<String, String> {
        let cli = find_hidhide_cli().ok_or_else(|| "HidHide not installed.".to_string())?;
        let self_exe = std::env::current_exe()
            .map_err(|e| format!("current_exe failed: {e}"))?
            .display()
            .to_string();

        let esc = |s: &str| s.replace('\'', "''");
        let c = esc(&cli.display().to_string());
        let script = format!(
            "& '{c}' --app-reg '{}'\r\n\
             if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}\r\n\
             & '{c}' --dev-hide '{}'\r\n\
             if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}\r\n\
             & '{c}' --cloak-on\r\n\
             exit $LASTEXITCODE\r\n",
            esc(&self_exe),
            esc(bt_instance_id),
        );
        let code = run_elevated_ps1_hidden("DualSenseBridge-HidHideCloak", &script)?;
        if code == 0 {
            Ok(format!("Cloaked raw BT HID ({bt_instance_id})"))
        } else {
            Err(format!("Elevated HidHideCLI exited with code {code}"))
        }
    }

    /// Runs `HidHideCLI --dev-unhide` elevated via UAC `"runas"` as fallback when non-elevated uncloak fails.
    #[allow(dead_code)]
    pub fn hidhide_uncloak_bt_elevated(bt_instance_id: &str) -> Result<String, String> {
        let cli = find_hidhide_cli().ok_or_else(|| "HidHide not installed.".to_string())?;
        let esc = |s: &str| s.replace('\'', "''");
        let c = esc(&cli.display().to_string());
        let script = format!(
            "& '{c}' --dev-unhide '{}'\r\n\
             exit $LASTEXITCODE\r\n",
            esc(bt_instance_id),
        );
        let code = run_elevated_ps1_hidden("DualSenseBridge-HidHideUncloak", &script)?;
        if code == 0 {
            Ok(format!("Uncloaked raw BT HID ({bt_instance_id})"))
        } else {
            Err(format!("Elevated HidHideCLI uncloak exited with code {code}"))
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win_rt {
    use super::*;

    pub fn set_current_thread_priority_highest() {}

    impl RealtimeAudioGuard {
        pub fn enter() -> Self {
            Self {}
        }
    }

    pub struct SingleInstanceGuard;
    impl SingleInstanceGuard {
        pub fn acquire() -> Option<Self> {
            Some(Self)
        }
    }

    #[allow(dead_code)]
    pub fn set_start_with_windows(_enable: bool) -> Result<(), String> {
        Ok(())
    }

    pub fn is_start_with_windows_enabled() -> bool {
        false
    }

    pub fn disable_power_throttling() {}

    pub struct HighResWaitTimer;
    impl HighResWaitTimer {
        pub fn new() -> Self {
            Self
        }
        pub fn sleep_us(&self, us: u64) {
            if us > 0 {
                std::thread::sleep(std::time::Duration::from_micros(us));
            }
        }
    }

    pub fn install_windows_drivers(
        _install_usbip: bool,
        _install_hidhide: bool,
    ) -> Result<DriverInstallOutcome, String> {
        Err("Driver auto-install is only supported on Windows.".into())
    }

    #[allow(dead_code)]
    pub fn hidhide_cloak_bt_elevated(_bt_instance_id: &str) -> Result<String, String> {
        Err("HidHide is only supported on Windows.".into())
    }

    #[allow(dead_code)]
    pub fn hidhide_uncloak_bt_elevated(_bt_instance_id: &str) -> Result<String, String> {
        Err("HidHide is only supported on Windows.".into())
    }
}

#[allow(unused_imports)]
pub use win_rt::{
    disable_power_throttling, hidhide_cloak_bt_elevated, hidhide_uncloak_bt_elevated,
    install_windows_drivers, is_start_with_windows_enabled, set_current_thread_priority_highest,
    set_start_with_windows, HighResWaitTimer, SingleInstanceGuard,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_driver_install_ps1_contains_official_sources_and_silent_flags() {
        let ps1 = build_driver_install_ps1(true, true);
        assert!(ps1.contains("vadimgrn/usbip-win2"));
        assert!(ps1.contains("/SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART"));
        assert!(ps1.contains("Nefarius.HidHide"));
        assert!(ps1.contains("nefarius/HidHide"));
        assert!(ps1.contains("/exenoui /qn /norestart"));
        assert!(ps1.contains("exit 3010"));
    }

    #[test]
    fn test_extract_run_exe_path_handles_args_quotes_and_unc_prefix() {
        assert_eq!(
            extract_run_exe_path(
                r#""C:\Program Files\DualSenseBridge\DualSenseBridge.exe" --minimized"#
            ),
            r"c:\program files\dualsensebridge\dualsensebridge.exe"
        );
        assert_eq!(
            extract_run_exe_path(
                r#""\\?\C:\Program Files\DualSenseBridge\DualSenseBridge.exe" --minimized"#
            ),
            r"c:\program files\dualsensebridge\dualsensebridge.exe"
        );
        assert_eq!(
            extract_run_exe_path(r"C:\Tools\DualSenseBridge.exe --minimized"),
            r"c:\tools\dualsensebridge.exe"
        );
    }
}

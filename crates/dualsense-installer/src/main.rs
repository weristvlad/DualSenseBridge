#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

//! DualSense Bridge — All-in-One Windows x64 Native Setup Wizard (zero external crates).
//! Embeds DualSenseBridge.exe, 64-bit opus.dll, official signed usbip-win2, and Nefarius HidHide.

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("DualSenseBridge-Setup-x64 is a Windows x64 installer binary.");
}

#[cfg(target_os = "windows")]
mod win_setup {
    use std::ffi::{c_void, OsStr};
    use std::fs;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::ptr::{null, null_mut};
    use std::sync::{Arc, Mutex};
    use std::thread;

    const PAYLOAD_APP_EXE: &[u8] = include_bytes!("../../../dist/installer-stage/DualSenseBridge.exe");
    const PAYLOAD_OPUS_DLL: &[u8] = include_bytes!("../../../dist/installer-stage/opus.dll");
    const PAYLOAD_PS1: &[u8] = include_bytes!("../../../dist/installer-stage/setup-windows-deps.ps1");
    const PAYLOAD_USBIP_EXE: &[u8] = include_bytes!("../../../dist/installer-stage/USBip-x64.exe");
    const PAYLOAD_HIDHIDE_EXE: &[u8] = include_bytes!("../../../dist/installer-stage/HidHide-x64.exe");

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hicon = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type Hmenu = *mut c_void;
    type Hdc = *mut c_void;
    type Hfont = *mut c_void;
    type Hgdiobj = *mut c_void;
    type Wparam = usize;
    type Lparam = isize;
    type Lresult = isize;

    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;

    const BS_PUSHBUTTON: u32 = 0x0000_0000;
    const BS_DEFPUSHBUTTON: u32 = 0x0000_0001;
    const BS_AUTOCHECKBOX: u32 = 0x0000_0003;
    const SS_LEFT: u32 = 0x0000_0000;
    const PBS_SMOOTH: u32 = 0x01;

    const WM_CREATE: u32 = 0x0001;
    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_SETFONT: u32 = 0x0030;
    const WM_COMMAND: u32 = 0x0111;
    const WM_CTLCOLORBTN: u32 = 0x0135;
    const WM_CTLCOLORSTATIC: u32 = 0x0138;
    const WM_APP: u32 = 0x8000;
    const WM_INSTALL_PROGRESS: u32 = WM_APP + 10;
    const WM_INSTALL_DONE: u32 = WM_APP + 11;

    const BM_GETCHECK: u32 = 0x00F0;
    const BM_SETCHECK: u32 = 0x00F1;
    const BST_CHECKED: usize = 1;
    const BST_UNCHECKED: usize = 0;

    const PBM_SETRANGE32: u32 = 0x0406;
    const PBM_SETPOS: u32 = 0x0402;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const GWLP_USERDATA: i32 = -21;
    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const CS_HREDRAW: u32 = 0x0002;
    const CS_VREDRAW: u32 = 0x0001;
    const IDC_ARROW: *const u16 = 32512 as *const u16;
    const IDI_APPLICATION: *const u16 = 32512 as *const u16;
    const ICC_STANDARD_CLASSES: u32 = 0x0000_4000;
    const ICC_PROGRESS_CLASS: u32 = 0x0000_0020;

    const TRANSPARENT: i32 = 1;
    const FW_NORMAL: i32 = 400;
    const FW_SEMIBOLD: i32 = 600;
    const FW_BOLD: i32 = 700;
    const DEFAULT_CHARSET: u32 = 1;
    const CLEARTYPE_QUALITY: u32 = 5;
    const DEFAULT_PITCH: u32 = 0;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_USE_IMMERSIVE_DARK_MODE_OLD: u32 = 19;

    const HKEY_CURRENT_USER: isize = -2147483647;
    const HKEY_LOCAL_MACHINE: isize = -2147483646;
    const KEY_SET_VALUE: u32 = 0x0002;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    const REG_SZ: u32 = 1;
    const REG_DWORD: u32 = 4;

    const MB_YESNO: u32 = 0x0000_0004;
    const MB_ICONQUESTION: u32 = 0x0000_0020;
    const MB_OK: u32 = 0x0000_0000;
    const MB_ICONWARNING: u32 = 0x0000_0030;
    const IDYES: i32 = 6;

    const ID_CHK_CORE: u16 = 101;
    const ID_CHK_USBIP: u16 = 102;
    const ID_CHK_HIDHIDE: u16 = 103;
    const ID_CHK_SHORTCUTS: u16 = 104;
    const ID_CHK_STARTUP: u16 = 105;

    const ID_BTN_INSTALL: u16 = 201;
    const ID_BTN_CANCEL: u16 = 202;
    const ID_BTN_LAUNCH: u16 = 203;
    const ID_BTN_REBOOT: u16 = 204;

    const RGB_BG: u32 = 0x001B_1614;
    const RGB_CARD: u32 = 0x0028_211D;
    const RGB_TEXT: u32 = 0x00F5_F2EE;
    const RGB_MUTED: u32 = 0x00B8_A696;
    const RGB_ACCENT: u32 = 0x00FF_A245;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: Hicon,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: Wparam,
        l_param: Lparam,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[repr(C)]
    struct InitCommonControlsEx {
        dw_size: u32,
        dw_icc: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lpModuleName: *const u16) -> Hinstance;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            dwExStyle: u32,
            lpClassName: *const u16,
            lpWindowName: *const u16,
            dwStyle: u32,
            x: i32,
            y: i32,
            nWidth: i32,
            nHeight: i32,
            hWndParent: Hwnd,
            hMenu: Hmenu,
            hInstance: Hinstance,
            lpParam: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
        fn GetMessageW(lpMsg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(lpMsg: *const Msg) -> i32;
        fn DispatchMessageW(lpMsg: *const Msg) -> Lresult;
        fn PostQuitMessage(nExitCode: i32);
        fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> i32;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, nCmdShow: i32) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn GetSystemMetrics(nIndex: i32) -> i32;
        fn LoadCursorW(hInst: Hinstance, name: *const u16) -> Hcursor;
        fn LoadIconW(hInst: Hinstance, name: *const u16) -> Hicon;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
        fn SetWindowTextW(hwnd: Hwnd, lpString: *const u16) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn FillRect(hdc: Hdc, lprc: *const Rect, hbr: Hbrush) -> i32;
        fn SetWindowLongPtrW(hwnd: Hwnd, nIndex: i32, dwNewLong: isize) -> isize;
        fn GetWindowLongPtrW(hwnd: Hwnd, nIndex: i32) -> isize;
        fn GetDlgItem(hwnd: Hwnd, nIDDlgItem: i32) -> Hwnd;
        fn EnableWindow(hwnd: Hwnd, bEnable: i32) -> i32;
        fn MessageBoxW(hwnd: Hwnd, lpText: *const u16, lpCaption: *const u16, uType: u32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateSolidBrush(color: u32) -> Hbrush;
        fn DeleteObject(ho: Hgdiobj) -> i32;
        fn SetTextColor(hdc: Hdc, color: u32) -> u32;
        fn SetBkColor(hdc: Hdc, color: u32) -> u32;
        fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
        fn CreateFontW(
            cHeight: i32,
            cWidth: i32,
            cEscapement: i32,
            cOrientation: i32,
            cWeight: i32,
            bItalic: u32,
            bUnderline: u32,
            bStrikeOut: u32,
            iCharSet: u32,
            iOutPrecision: u32,
            iClipPrecision: u32,
            iQuality: u32,
            iPitchAndFamily: u32,
            pszFaceName: *const u16,
        ) -> Hfont;
    }

    #[link(name = "comctl32")]
    extern "system" {
        fn InitCommonControlsEx(picce: *const InitCommonControlsEx) -> i32;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: Hwnd,
            dwAttribute: u32,
            pvAttribute: *const c_void,
            cbAttribute: u32,
        ) -> i32;
    }

    #[link(name = "uxtheme")]
    extern "system" {
        fn SetWindowTheme(hwnd: Hwnd, pszSubAppName: *const u16, pszSubIdList: *const u16) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            hKey: isize,
            lpSubKey: *const u16,
            reserved: u32,
            lpClass: *const u16,
            dwOptions: u32,
            samDesired: u32,
            lpSecurityAttributes: *const c_void,
            phkResult: *mut isize,
            lpdwDisposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            hKey: isize,
            lpValueName: *const u16,
            reserved: u32,
            dwType: u32,
            lpData: *const u8,
            cbData: u32,
        ) -> i32;
        fn RegCloseKey(hKey: isize) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn install_dir() -> PathBuf {
        if let Ok(pf) = std::env::var("ProgramFiles") {
            return PathBuf::from(pf).join("DualSenseBridge");
        }
        PathBuf::from(r"C:\Program Files\DualSenseBridge")
    }

    fn usbip_already_installed() -> bool {
        Path::new(r"C:\Program Files\USBip\usbip.exe").is_file()
            || Path::new(r"C:\Program Files\usbip-win2\usbip.exe").is_file()
    }

    fn hidhide_already_installed() -> bool {
        Path::new(r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe")
            .is_file()
            || Path::new(r"C:\Program Files\Nefarius Software Solutions\HidHide\HidHideCLI.exe")
                .is_file()
    }

    fn reg_set_sz(root: isize, subkey: &str, name: &str, value: &str) {
        let sk = wide(subkey);
        let nm = wide(name);
        let vl = wide(value);
        let mut hkey: isize = 0;
        let rc = unsafe {
            RegCreateKeyExW(
                root,
                sk.as_ptr(),
                0,
                null(),
                0,
                KEY_SET_VALUE | KEY_WOW64_64KEY,
                null(),
                &mut hkey,
                null_mut(),
            )
        };
        if rc == 0 {
            unsafe {
                RegSetValueExW(
                    hkey,
                    nm.as_ptr(),
                    0,
                    REG_SZ,
                    vl.as_ptr() as *const u8,
                    (vl.len() * 2) as u32,
                );
                RegCloseKey(hkey);
            }
        }
    }

    fn reg_set_dword(root: isize, subkey: &str, name: &str, value: u32) {
        let sk = wide(subkey);
        let nm = wide(name);
        let mut hkey: isize = 0;
        let rc = unsafe {
            RegCreateKeyExW(
                root,
                sk.as_ptr(),
                0,
                null(),
                0,
                KEY_SET_VALUE | KEY_WOW64_64KEY,
                null(),
                &mut hkey,
                null_mut(),
            )
        };
        if rc == 0 {
            let bytes = value.to_le_bytes();
            unsafe {
                RegSetValueExW(
                    hkey,
                    nm.as_ptr(),
                    0,
                    REG_DWORD,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                );
                RegCloseKey(hkey);
            }
        }
    }

    #[derive(Clone, Copy)]
    struct InstallOptions {
        install_usbip: bool,
        install_hidhide: bool,
        create_shortcuts: bool,
        start_with_windows: bool,
    }

    struct InstallResult {
        ok: bool,
        reboot_needed: bool,
        summary: String,
    }

    fn run_install(opts: InstallOptions, mut report: impl FnMut(u32, &str)) -> InstallResult {
        let dir = install_dir();
        let app_exe = dir.join("DualSenseBridge.exe");
        let opus_dll = dir.join("opus.dll");
        let deps_ps1 = dir.join("setup-windows-deps.ps1");
        let uninstall_ps1 = dir.join("Uninstall.ps1");

        report(5, "Stopping any running DualSenseBridge instance...");
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", "DualSenseBridge.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        thread::sleep(std::time::Duration::from_millis(250));

        report(15, "Installing DualSenseBridge.exe + 64-bit opus.dll...");
        if let Err(e) = fs::create_dir_all(&dir) {
            return InstallResult {
                ok: false,
                reboot_needed: false,
                summary: format!("Failed to create {}: {e}", dir.display()),
            };
        }
        if let Err(e) = fs::write(&app_exe, PAYLOAD_APP_EXE) {
            return InstallResult {
                ok: false,
                reboot_needed: false,
                summary: format!("Failed to write DualSenseBridge.exe: {e}"),
            };
        }
        if let Err(e) = fs::write(&opus_dll, PAYLOAD_OPUS_DLL) {
            return InstallResult {
                ok: false,
                reboot_needed: false,
                summary: format!("Failed to write opus.dll: {e}"),
            };
        }
        let _ = fs::write(&deps_ps1, PAYLOAD_PS1);

        // Write clean self-deleting PowerShell uninstaller
        let uninst_script = format!(
            r#"param([switch]$Quiet)
$ErrorActionPreference = 'SilentlyContinue'
if (-not $Quiet) {{
    Add-Type -AssemblyName PresentationFramework
    $r = [System.Windows.MessageBox]::Show('Uninstall DualSense Bridge?', 'DualSense Bridge Uninstall', 'YesNo', 'Question')
    if ($r -ne 'Yes') {{ exit 0 }}
}}
taskkill /F /IM DualSenseBridge.exe | Out-Null
Start-Sleep -Milliseconds 300
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'DualSenseBridge' -ErrorAction SilentlyContinue
Remove-Item -Force "$env:PUBLIC\Desktop\DualSense Bridge.lnk" -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\DualSense Bridge" -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\DualSenseBridge' -ErrorAction SilentlyContinue
Start-Process -FilePath 'cmd.exe' -ArgumentList '/c timeout /t 1 /nobreak >nul & rmdir /s /q "{}"' -WindowStyle Hidden
"#,
            dir.display()
        );
        let _ = fs::write(&uninstall_ps1, uninst_script);

        let mut reboot_needed = false;
        let mut warnings: Vec<String> = Vec::new();
        let tmp_dir = std::env::temp_dir().join("DualSenseBridge-Setup-Tmp");
        let _ = fs::create_dir_all(&tmp_dir);

        // Install usbip-win2
        if opts.install_usbip {
            if usbip_already_installed() {
                report(45, "usbip-win2 already installed — keeping existing driver.");
            } else {
                report(35, "Installing usbip-win2 Virtual USB Driver (please wait)...");
                let tmp_exe = tmp_dir.join("USBip-x64.exe");
                match fs::write(&tmp_exe, PAYLOAD_USBIP_EXE) {
                    Ok(()) => {
                        let res = Command::new(&tmp_exe)
                            .args(["/SP-", "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
                            .creation_flags(CREATE_NO_WINDOW)
                            .status();
                        let _ = fs::remove_file(&tmp_exe);
                        match res {
                            Ok(st) if matches!(st.code(), Some(0) | Some(3010)) => {
                                reboot_needed = true;
                                report(58, "usbip-win2 driver installed!");
                            }
                            Ok(st) => {
                                warnings.push(format!(
                                    "usbip-win2 returned code {:?} (can retry inside app)",
                                    st.code()
                                ));
                            }
                            Err(e) => warnings.push(format!("usbip-win2 launch failed: {e}")),
                        }
                    }
                    Err(e) => warnings.push(format!("Failed extracting usbip-win2: {e}")),
                }
            }
        }

        // Install Nefarius HidHide
        if opts.install_hidhide {
            if hidhide_already_installed() {
                report(75, "Nefarius HidHide already installed — keeping existing driver.");
            } else {
                report(65, "Installing Nefarius HidHide Driver (please wait)...");
                let tmp_exe = tmp_dir.join("HidHide-x64.exe");
                match fs::write(&tmp_exe, PAYLOAD_HIDHIDE_EXE) {
                    Ok(()) => {
                        let res = Command::new(&tmp_exe)
                            .args(["/exenoui", "/qn", "/norestart"])
                            .creation_flags(CREATE_NO_WINDOW)
                            .status();
                        let _ = fs::remove_file(&tmp_exe);
                        match res {
                            Ok(st) if matches!(st.code(), Some(0) | Some(3010)) => {
                                reboot_needed = true;
                                report(84, "Nefarius HidHide driver installed!");
                            }
                            Ok(st) => {
                                warnings.push(format!(
                                    "HidHide returned code {:?} (can retry inside app)",
                                    st.code()
                                ));
                            }
                            Err(e) => warnings.push(format!("HidHide launch failed: {e}")),
                        }
                    }
                    Err(e) => warnings.push(format!("Failed extracting HidHide: {e}")),
                }
            }
        }
        let _ = fs::remove_dir_all(&tmp_dir);

        // Pre-configure HidHide while elevated (registers DualSenseBridge.exe + cloaks paired BT DualSense!)
        let hidhide_cli = PathBuf::from(
            r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe",
        );
        if hidhide_cli.is_file() {
            report(86, "Configuring HidHide whitelist & BT DualSense cloaking...");
            let ps_cloak = format!(
                "$ErrorActionPreference='SilentlyContinue'; \
                 $cli='{cli}'; $exe='{exe}'; \
                 & $cli --app-reg $exe | Out-Null; \
                 Get-PnpDevice -Class HIDClass | Where-Object {{ \
                     $_.InstanceId -like 'HID\\{{00001124-*VID&0002054C_PID&0CE6*' -or \
                     $_.InstanceId -like 'HID\\{{00001124-*VID&0002054C_PID&0DF2*' \
                 }} | ForEach-Object {{ & $cli --dev-hide $_.InstanceId | Out-Null }}; \
                 & $cli --cloak-on | Out-Null;",
                cli = hidhide_cli.display().to_string().replace('\'', "''"),
                exe = app_exe.display().to_string().replace('\'', "''"),
            );
            let _ = Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_cloak])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }

        // Register Windows Add/Remove Programs
        report(90, "Registering Add/Remove Programs & shortcuts...");
        let uninst_key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\DualSenseBridge";
        let uninst_cmd = format!(
            "powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"",
            uninstall_ps1.display()
        );
        reg_set_sz(HKEY_LOCAL_MACHINE, uninst_key, "DisplayName", "DualSense Bridge");
        reg_set_sz(HKEY_LOCAL_MACHINE, uninst_key, "DisplayVersion", env!("CARGO_PKG_VERSION"));
        reg_set_sz(HKEY_LOCAL_MACHINE, uninst_key, "Publisher", "DualSense Bridge");
        reg_set_sz(
            HKEY_LOCAL_MACHINE,
            uninst_key,
            "InstallLocation",
            &dir.display().to_string(),
        );
        reg_set_sz(
            HKEY_LOCAL_MACHINE,
            uninst_key,
            "DisplayIcon",
            &format!("{},0", app_exe.display()),
        );
        reg_set_sz(HKEY_LOCAL_MACHINE, uninst_key, "UninstallString", &uninst_cmd);
        reg_set_dword(HKEY_LOCAL_MACHINE, uninst_key, "NoModify", 1);
        reg_set_dword(HKEY_LOCAL_MACHINE, uninst_key, "NoRepair", 1);
        reg_set_dword(HKEY_LOCAL_MACHINE, uninst_key, "EstimatedSize", 8192);

        if opts.start_with_windows {
            reg_set_sz(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Run",
                "DualSenseBridge",
                &format!("\"{}\" --minimized", app_exe.display()),
            );
        }

        // Create Desktop & Start Menu shortcuts via WScript.Shell
        if opts.create_shortcuts {
            let ps_links = format!(
                "$ws = New-Object -ComObject WScript.Shell; \
                 $sm = \"$env:ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\DualSense Bridge\"; \
                 New-Item -ItemType Directory -Force -Path $sm | Out-Null; \
                 $s1 = $ws.CreateShortcut(\"$sm\\DualSense Bridge.lnk\"); \
                 $s1.TargetPath = '{exe}'; $s1.WorkingDirectory = '{dir}'; $s1.IconLocation = '{exe},0'; $s1.Save(); \
                 $s2 = $ws.CreateShortcut(\"$env:PUBLIC\\Desktop\\DualSense Bridge.lnk\"); \
                 $s2.TargetPath = '{exe}'; $s2.WorkingDirectory = '{dir}'; $s2.IconLocation = '{exe},0'; $s2.Save();",
                exe = app_exe.display().to_string().replace('\'', "''"),
                dir = dir.display().to_string().replace('\'', "''"),
            );
            let _ = Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_links])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }

        report(100, "Installation complete!");
        let mut summary = if reboot_needed {
            "Installed! Reboot Windows once to activate usbip-win2 & HidHide drivers.".to_string()
        } else {
            "Installed successfully! Ready to launch DualSense Bridge.".to_string()
        };
        if !warnings.is_empty() {
            summary.push_str(&format!(" ({})", warnings.join("; ")));
        }
        InstallResult {
            ok: true,
            reboot_needed,
            summary,
        }
    }

    struct SharedProgress {
        percent: u32,
        text: String,
        result: Option<InstallResult>,
    }

    struct UiState {
        h_inst: Hinstance,
        bg_brush: Hbrush,
        card_brush: Hbrush,
        font_title: Hfont,
        font_section: Hfont,
        font_body: Hfont,
        font_small: Hfont,
        lbl_progress: Hwnd,
        progress_bar: Hwnd,
        btn_install: Hwnd,
        btn_cancel: Hwnd,
        btn_launch: Hwnd,
        btn_reboot: Hwnd,
        card_labels: Vec<Hwnd>,
        accent_labels: Vec<Hwnd>,
        muted_labels: Vec<Hwnd>,
        shared: Arc<Mutex<SharedProgress>>,
        installing: bool,
    }

    impl UiState {
        fn new(h_inst: Hinstance) -> Self {
            unsafe {
                let face = wide("Segoe UI");
                Self {
                    h_inst,
                    bg_brush: CreateSolidBrush(RGB_BG),
                    card_brush: CreateSolidBrush(RGB_CARD),
                    font_title: CreateFontW(
                        -20, 0, 0, 0, FW_BOLD, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY,
                        DEFAULT_PITCH, face.as_ptr(),
                    ),
                    font_section: CreateFontW(
                        -14, 0, 0, 0, FW_SEMIBOLD, 0, 0, 0, DEFAULT_CHARSET, 0, 0,
                        CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr(),
                    ),
                    font_body: CreateFontW(
                        -13, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY,
                        DEFAULT_PITCH, face.as_ptr(),
                    ),
                    font_small: CreateFontW(
                        -12, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY,
                        DEFAULT_PITCH, face.as_ptr(),
                    ),
                    lbl_progress: null_mut(),
                    progress_bar: null_mut(),
                    btn_install: null_mut(),
                    btn_cancel: null_mut(),
                    btn_launch: null_mut(),
                    btn_reboot: null_mut(),
                    card_labels: Vec::new(),
                    accent_labels: Vec::new(),
                    muted_labels: Vec::new(),
                    shared: Arc::new(Mutex::new(SharedProgress {
                        percent: 0,
                        text: "Ready to install.".into(),
                        result: None,
                    })),
                    installing: false,
                }
            }
        }
    }

    impl Drop for UiState {
        fn drop(&mut self) {
            unsafe {
                DeleteObject(self.bg_brush);
                DeleteObject(self.card_brush);
                DeleteObject(self.font_title);
                DeleteObject(self.font_section);
                DeleteObject(self.font_body);
                DeleteObject(self.font_small);
            }
        }
    }

    unsafe fn load_app_icon(h_inst: Hinstance) -> Hicon {
        let custom = LoadIconW(h_inst, 1 as *const u16);
        if !custom.is_null() {
            custom
        } else {
            LoadIconW(null_mut(), IDI_APPLICATION)
        }
    }

    unsafe fn make_label(
        parent: Hwnd,
        h_inst: Hinstance,
        text: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        font: Hfont,
    ) -> Hwnd {
        let cls = wide("STATIC");
        let txt = wide(text);
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_LEFT,
            x,
            y,
            w,
            h,
            parent,
            null_mut(),
            h_inst,
            null_mut(),
        );
        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        hwnd
    }

    unsafe fn make_checkbox(
        parent: Hwnd,
        h_inst: Hinstance,
        id: u16,
        text: &str,
        x: i32,
        y: i32,
        w: i32,
        font: Hfont,
        checked: bool,
        enabled: bool,
    ) -> Hwnd {
        let cls = wide("BUTTON");
        let txt = wide(text);
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX,
            x,
            y,
            w,
            22,
            parent,
            id as usize as Hmenu,
            h_inst,
            null_mut(),
        );
        let empty = wide("");
        SetWindowTheme(hwnd, empty.as_ptr(), empty.as_ptr());
        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        SendMessageW(
            hwnd,
            BM_SETCHECK,
            if checked { BST_CHECKED } else { BST_UNCHECKED },
            0,
        );
        if !enabled {
            EnableWindow(hwnd, 0);
        }
        hwnd
    }

    unsafe fn make_button(
        parent: Hwnd,
        h_inst: Hinstance,
        id: u16,
        text: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        font: Hfont,
        default_btn: bool,
    ) -> Hwnd {
        let cls = wide("BUTTON");
        let txt = wide(text);
        let style = WS_CHILD
            | WS_VISIBLE
            | WS_TABSTOP
            | if default_btn {
                BS_DEFPUSHBUTTON
            } else {
                BS_PUSHBUTTON
            };
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            txt.as_ptr(),
            style,
            x,
            y,
            w,
            h,
            parent,
            id as usize as Hmenu,
            h_inst,
            null_mut(),
        );
        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        hwnd
    }

    unsafe fn is_checked(hwnd: Hwnd, id: u16) -> bool {
        let c = GetDlgItem(hwnd, id as i32);
        SendMessageW(c, BM_GETCHECK, 0, 0) as usize == BST_CHECKED
    }

    unsafe fn populate_ui(hwnd: Hwnd, st: &mut UiState) {
        let h_inst = st.h_inst;

        let title = make_label(
            hwnd,
            h_inst,
            "DualSense Bridge  —  Windows Setup (v0.1.0)",
            22,
            14,
            500,
            26,
            st.font_title,
        );
        st.accent_labels.push(title);

        let sub = make_label(
            hwnd,
            h_inst,
            "All-in-One Installer — Native USB DualSense Driver over Bluetooth for Windows",
            22,
            42,
            500,
            18,
            st.font_small,
        );
        st.muted_labels.push(sub);

        // Info card
        let usbip_ok = usbip_already_installed();
        let hh_ok = hidhide_already_installed();
        let c1 = make_label(
            hwnd,
            h_inst,
            &format!("Install Folder:  {}", install_dir().display()),
            32,
            74,
            480,
            18,
            st.font_body,
        );
        let c2 = make_label(
            hwnd,
            h_inst,
            &format!(
                "usbip-win2 Driver:  {}",
                if usbip_ok {
                    "Already installed (OK)"
                } else {
                    "Bundled offline — will auto-install"
                }
            ),
            32,
            96,
            480,
            18,
            st.font_small,
        );
        let c3 = make_label(
            hwnd,
            h_inst,
            &format!(
                "HidHide Driver:  {}",
                if hh_ok {
                    "Already installed (OK)"
                } else {
                    "Bundled offline — will auto-install"
                }
            ),
            32,
            115,
            480,
            18,
            st.font_small,
        );
        let c4 = make_label(
            hwnd,
            h_inst,
            "64-bit opus.dll:  Bundled (Controller Speaker, 3.5mm Audio & Mic Ready)",
            32,
            134,
            480,
            18,
            st.font_small,
        );
        st.card_labels.extend_from_slice(&[c1, c2, c3, c4]);
        st.muted_labels.extend_from_slice(&[c2, c3, c4]);

        // Component checkboxes
        let sec = make_label(hwnd, h_inst, "Components to Install", 22, 170, 300, 20, st.font_section);
        st.accent_labels.push(sec);

        make_checkbox(
            hwnd,
            h_inst,
            ID_CHK_CORE,
            "DualSense Bridge App + 2D Hardware Test + 64-bit opus.dll (Required)",
            22,
            196,
            500,
            st.font_body,
            true,
            false,
        );
        make_checkbox(
            hwnd,
            h_inst,
            ID_CHK_USBIP,
            "usbip-win2 Virtual USB Driver (Required for HD Haptics & Adaptive Triggers)",
            22,
            224,
            500,
            st.font_body,
            true,
            true,
        );
        make_checkbox(
            hwnd,
            h_inst,
            ID_CHK_HIDHIDE,
            "Nefarius HidHide Driver (Recommended — prevents double controller in games)",
            22,
            252,
            500,
            st.font_body,
            true,
            true,
        );
        make_checkbox(
            hwnd,
            h_inst,
            ID_CHK_SHORTCUTS,
            "Create Desktop & Start Menu Shortcuts",
            22,
            280,
            500,
            st.font_body,
            true,
            true,
        );
        make_checkbox(
            hwnd,
            h_inst,
            ID_CHK_STARTUP,
            "Start DualSense Bridge automatically with Windows (Minimized to Tray)",
            22,
            308,
            500,
            st.font_body,
            false,
            true,
        );

        // Progress bar & status
        st.lbl_progress = make_label(
            hwnd,
            h_inst,
            "Click 'Install Now' to set up everything automatically.",
            22,
            344,
            498,
            20,
            st.font_small,
        );
        st.muted_labels.push(st.lbl_progress);

        let pb_cls = wide("msctls_progress32");
        let empty = wide("");
        st.progress_bar = CreateWindowExW(
            0,
            pb_cls.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | PBS_SMOOTH,
            22,
            368,
            498,
            18,
            hwnd,
            null_mut(),
            h_inst,
            null_mut(),
        );
        SendMessageW(st.progress_bar, PBM_SETRANGE32, 0, 100);
        SendMessageW(st.progress_bar, PBM_SETPOS, 0, 0);

        // Buttons
        st.btn_install = make_button(hwnd, h_inst, ID_BTN_INSTALL, "Install Now", 290, 400, 120, 32, st.font_section, true);
        st.btn_cancel = make_button(hwnd, h_inst, ID_BTN_CANCEL, "Cancel", 418, 400, 102, 32, st.font_body, false);

        st.btn_launch = make_button(hwnd, h_inst, ID_BTN_LAUNCH, "Launch App", 156, 400, 122, 32, st.font_body, false);
        st.btn_reboot = make_button(hwnd, h_inst, ID_BTN_REBOOT, "Reboot Now", 286, 400, 124, 32, st.font_section, true);
        ShowWindow(st.btn_launch, SW_HIDE);
        ShowWindow(st.btn_reboot, SW_HIDE);
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        wparam: Wparam,
        lparam: Lparam,
    ) -> Lresult {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut UiState;

        match msg {
            WM_CREATE => {
                let dark: i32 = 1;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark as *const i32 as *const c_void,
                    size_of::<i32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE_OLD,
                    &dark as *const i32 as *const c_void,
                    size_of::<i32>() as u32,
                );
                0
            }
            WM_ERASEBKGND => {
                if let Some(st) = ptr.as_ref() {
                    let hdc = wparam as Hdc;
                    let mut rc = Rect { left: 0, top: 0, right: 0, bottom: 0 };
                    GetClientRect(hwnd, &mut rc);
                    FillRect(hdc, &rc, st.bg_brush);
                    let card = Rect { left: 20, top: 66, right: rc.right - 20, bottom: 158 };
                    FillRect(hdc, &card, st.card_brush);
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                if let Some(st) = ptr.as_ref() {
                    let hdc = wparam as Hdc;
                    let ctrl = lparam as Hwnd;
                    SetBkMode(hdc, TRANSPARENT);
                    let in_card = st.card_labels.contains(&ctrl);
                    if st.accent_labels.contains(&ctrl) {
                        SetTextColor(hdc, RGB_ACCENT);
                    } else if st.muted_labels.contains(&ctrl) {
                        SetTextColor(hdc, RGB_MUTED);
                    } else {
                        SetTextColor(hdc, RGB_TEXT);
                    }
                    if in_card {
                        SetBkColor(hdc, RGB_CARD);
                        return st.card_brush as Lresult;
                    } else {
                        SetBkColor(hdc, RGB_BG);
                        return st.bg_brush as Lresult;
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_INSTALL_PROGRESS => {
                if let Some(st) = ptr.as_ref() {
                    if let Ok(g) = st.shared.lock() {
                        SendMessageW(st.progress_bar, PBM_SETPOS, g.percent as usize, 0);
                        SetWindowTextW(st.lbl_progress, wide(&g.text).as_ptr());
                    }
                }
                0
            }
            WM_INSTALL_DONE => {
                if let Some(st) = ptr.as_mut() {
                    st.installing = false;
                    let res_opt = st.shared.lock().ok().and_then(|mut g| g.result.take());
                    if let Some(res) = res_opt {
                        SetWindowTextW(st.lbl_progress, wide(&res.summary).as_ptr());
                        if res.ok {
                            ShowWindow(st.btn_install, SW_HIDE);
                            ShowWindow(st.btn_launch, SW_SHOW);
                            if res.reboot_needed {
                                ShowWindow(st.btn_reboot, SW_SHOW);
                            }
                            SetWindowTextW(st.btn_cancel, wide("Finish").as_ptr());
                            EnableWindow(st.btn_cancel, 1);
                        } else {
                            EnableWindow(st.btn_install, 1);
                            EnableWindow(st.btn_cancel, 1);
                            let cap = wide("DualSense Bridge Setup — Error");
                            let body = wide(&res.summary);
                            MessageBoxW(hwnd, body.as_ptr(), cap.as_ptr(), MB_OK | MB_ICONWARNING);
                        }
                    }
                }
                0
            }
            WM_COMMAND => {
                let id = (wparam & 0xFFFF) as u16;
                if let Some(st) = ptr.as_mut() {
                    match id {
                        ID_BTN_INSTALL if !st.installing => {
                            st.installing = true;
                            EnableWindow(st.btn_install, 0);
                            EnableWindow(st.btn_cancel, 0);
                            for cid in [ID_CHK_USBIP, ID_CHK_HIDHIDE, ID_CHK_SHORTCUTS, ID_CHK_STARTUP] {
                                EnableWindow(GetDlgItem(hwnd, cid as i32), 0);
                            }
                            let opts = InstallOptions {
                                install_usbip: is_checked(hwnd, ID_CHK_USBIP),
                                install_hidhide: is_checked(hwnd, ID_CHK_HIDHIDE),
                                create_shortcuts: is_checked(hwnd, ID_CHK_SHORTCUTS),
                                start_with_windows: is_checked(hwnd, ID_CHK_STARTUP),
                            };
                            let shared = Arc::clone(&st.shared);
                            let hwnd_raw = hwnd as usize;
                            thread::spawn(move || {
                                let res = run_install(opts, |pct, msg| {
                                    if let Ok(mut g) = shared.lock() {
                                        g.percent = pct;
                                        g.text = msg.to_string();
                                    }
                                    PostMessageW(hwnd_raw as Hwnd, WM_INSTALL_PROGRESS, 0, 0);
                                });
                                if let Ok(mut g) = shared.lock() {
                                    g.result = Some(res);
                                }
                                PostMessageW(hwnd_raw as Hwnd, WM_INSTALL_DONE, 0, 0);
                            });
                        }
                        ID_BTN_LAUNCH => {
                            let exe = install_dir().join("DualSenseBridge.exe");
                            // Launch via explorer.exe so the app starts de-elevated (normal user integrity)
                            // for seamless Windows 11 system tray & taskbar integration.
                            if Command::new("explorer.exe").arg(&exe).spawn().is_err() {
                                let _ = Command::new(&exe).spawn();
                            }
                            DestroyWindow(hwnd);
                        }
                        ID_BTN_REBOOT => {
                            let cap = wide("Reboot Windows Now?");
                            let txt = wide(
                                "Save any open work before rebooting.\n\nReboot Windows now to activate usbip-win2 & HidHide?",
                            );
                            if MessageBoxW(hwnd, txt.as_ptr(), cap.as_ptr(), MB_YESNO | MB_ICONQUESTION) == IDYES {
                                let _ = Command::new("shutdown")
                                    .args(["/r", "/t", "0"])
                                    .creation_flags(CREATE_NO_WINDOW)
                                    .spawn();
                                DestroyWindow(hwnd);
                            }
                        }
                        ID_BTN_CANCEL => {
                            if !st.installing {
                                DestroyWindow(hwnd);
                            }
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_CLOSE => {
                if let Some(st) = ptr.as_ref() {
                    if st.installing {
                        return 0;
                    }
                }
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run() {
        let silent = std::env::args().any(|a| a == "--silent" || a == "/S" || a == "/VERYSILENT");
        if silent {
            let res = run_install(
                InstallOptions {
                    install_usbip: true,
                    install_hidhide: true,
                    create_shortcuts: true,
                    start_with_windows: false,
                },
                |_, _| {},
            );
            if !res.ok {
                std::process::exit(1);
            }
            if res.reboot_needed {
                std::process::exit(3010);
            }
            return;
        }

        unsafe {
            let icc = InitCommonControlsEx {
                dw_size: size_of::<InitCommonControlsEx>() as u32,
                dw_icc: ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS,
            };
            InitCommonControlsEx(&icc);

            let h_inst = GetModuleHandleW(null());
            let class_name = wide("DualSenseBridgeSetupWizard");
            let title = wide(&format!("DualSense Bridge Setup v{}", env!("CARGO_PKG_VERSION")));

            let state = Box::new(UiState::new(h_inst));
            let bg_brush = state.bg_brush;
            let app_icon = load_app_icon(h_inst);

            let wc = WndClassExW {
                cb_size: size_of::<WndClassExW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfn_wnd_proc: wnd_proc,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: h_inst,
                h_icon: app_icon,
                h_cursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbr_background: bg_brush,
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: app_icon,
            };
            RegisterClassExW(&wc);

            let win_w = 556;
            let win_h = 486;
            let sx = GetSystemMetrics(SM_CXSCREEN);
            let sy = GetSystemMetrics(SM_CYSCREEN);
            let x = ((sx - win_w) / 2).max(40);
            let y = ((sy - win_h) / 2).max(40);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
                x,
                y,
                win_w,
                win_h,
                null_mut(),
                null_mut(),
                h_inst,
                null_mut(),
            );
            if hwnd.is_null() {
                return;
            }

            let state_ptr = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            populate_ui(hwnd, &mut *state_ptr);
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);

            let mut msg: Msg = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(state_ptr));
        }
    }
}

#[cfg(target_os = "windows")]
fn main() {
    win_setup::run();
}

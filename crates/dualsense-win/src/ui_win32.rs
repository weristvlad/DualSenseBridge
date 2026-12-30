//! Native Windows 11 Dark-Mode Win32 Settings, Overview & Hardware Test UI + System Tray.
//!
//! 3-Tab DPI-aware architecture (zero external crates):
//!   - Tab 0 (`Main`): Connection & Virtual USB dashboard, Drivers & Live Latency metrics,
//!     and Bluetooth Adapter & Link Health Checker with one-click Weak BT optimization.
//!   - Tab 1 (`Settings`): Clean 2x2 grouped settings + live English/Russian language toggle.
//!   - Tab 2 (`Test`): Anti-aliased GDI+ DualSense vector canvas + Trigger & Haptics/Audio tests.

use std::sync::Arc;

use crate::bridge::BridgeManager;

pub fn run_settings_gui(mgr: Arc<BridgeManager>, start_minimized: bool) {
    imp::run_settings_gui(mgr, start_minimized);
}

pub fn focus_existing_window() {
    imp::focus_existing_window();
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn run_settings_gui(_mgr: Arc<BridgeManager>, _start_minimized: bool) {
        eprintln!(
            "DualSenseBridge Win32 GUI is Windows-only. \
             Use `--cli` or `--selftest` on macOS/Linux."
        );
    }

    pub fn focus_existing_window() {}
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::collections::HashMap;
    use std::ffi::{c_void, OsStr};
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use dualsense_usbip::{IdleLightbarMode, LightbarMode};

    use crate::bridge::{BtHealthGrade, TestSoundKind, TriggerPreset};
    use crate::config::BridgeSettings;
    use crate::i18n::{bt_diagnosis_tip, bt_grade_badge, strings, trigger_preset_label, Lang};
    use crate::pad_canvas_win32::{
        create_pad_canvas, set_pad_canvas_dpi, shutdown_gdiplus, update_pad_canvas,
    };
    use crate::updater::{
        check_for_updates, download_and_launch_installer, open_url_in_browser, DownloadStage,
        ReleaseInfo, UpdateCheckOutcome, APP_VERSION,
    };
    use crate::win_system::{set_start_with_windows, DriverInstallOutcome};

    static UPDATE_BUSY: AtomicBool = AtomicBool::new(false);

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
    const WS_VSCROLL: u32 = 0x0020_0000;

    const BS_PUSHBUTTON: u32 = 0x0000_0000;
    const BS_AUTOCHECKBOX: u32 = 0x0000_0003;
    const CBS_DROPDOWNLIST: u32 = 0x0003;
    const SS_LEFT: u32 = 0x0000_0000;
    const SS_RIGHT: u32 = 0x0000_0002;
    const TBS_HORZ: u32 = 0x0000;
    const TBS_AUTOTICKS: u32 = 0x0001;
    const PBS_SMOOTH: u32 = 0x01;

    const WM_NULL: u32 = 0x0000;
    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_SETFONT: u32 = 0x0030;
    const WM_CONTEXTMENU: u32 = 0x007B;
    const WM_COMMAND: u32 = 0x0111;
    const WM_TIMER: u32 = 0x0113;
    const WM_HSCROLL: u32 = 0x0114;
    const WM_CTLCOLORSTATIC: u32 = 0x0138;
    const WM_CTLCOLORBTN: u32 = 0x0135;
    const WM_CTLCOLORLISTBOX: u32 = 0x0134;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_DPICHANGED: u32 = 0x02E0;
    const WM_APP: u32 = 0x8000;
    const WM_TRAYICON: u32 = WM_APP + 1;
    const WM_SHOW_EXISTING: u32 = WM_APP + 2;
    const WM_QUIT_FOR_UPDATE: u32 = WM_APP + 3;
    const WM_APP_UPDATE_CHECK_DONE: u32 = WM_APP + 4;
    const WM_APP_UPDATE_DL_DONE: u32 = WM_APP + 5;
    const WM_APP_DRIVER_DONE: u32 = WM_APP + 6;
    const WM_APP_UPDATE_PROGRESS: u32 = WM_APP + 7;
    const WM_APP_ACTION_DONE: u32 = WM_APP + 8;

    const NIN_SELECT: u32 = 0x0400;
    const NIN_KEYSELECT: u32 = 0x0401;

    const BN_CLICKED: u16 = 0;
    const CBN_SELCHANGE: u16 = 1;
    const BM_GETCHECK: u32 = 0x00F0;
    const BM_SETCHECK: u32 = 0x00F1;
    const BST_UNCHECKED: usize = 0;
    const BST_CHECKED: usize = 1;
    const CB_ADDSTRING: u32 = 0x0143;
    const CB_RESETCONTENT: u32 = 0x014B;
    const CB_GETCURSEL: u32 = 0x0147;
    const CB_SETCURSEL: u32 = 0x014E;
    const TBM_GETPOS: u32 = 0x0400;
    const TBM_SETPOS: u32 = 0x0405;
    const TBM_SETRANGE: u32 = 0x0406;
    const TBM_SETTICFREQ: u32 = 0x0414;
    const TB_THUMBPOSITION: u16 = 4;
    const TB_ENDTRACK: u16 = 8;
    const PBM_SETRANGE32: u32 = 0x0406;
    const PBM_SETPOS: u32 = 0x0402;
    const PBM_SETBARCOLOR: u32 = 0x0409;
    const PBM_SETBKCOLOR: u32 = 0x2001;

    const SW_HIDE: i32 = 0;
    const SW_SHOWNORMAL: i32 = 1;
    const SW_RESTORE: i32 = 9;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const GWLP_USERDATA: i32 = -21;
    const CS_HREDRAW: u32 = 0x0002;
    const CS_VREDRAW: u32 = 0x0001;
    const IDC_ARROW: usize = 32512;
    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTCOLOR: u32 = 0x0000;
    const LR_SHARED: u32 = 0x8000;
    const SM_CXSMICON: i32 = 49;
    const SM_CYSMICON: i32 = 50;
    const SM_CXICON: i32 = 11;
    const SM_CYICON: i32 = 12;
    const IDI_APP_ICON: usize = 1;
    const ICC_BAR_CLASSES: u32 = 0x0000_0004;
    const ICC_PROGRESS_CLASS: u32 = 0x0000_0020;
    const ICC_STANDARD_CLASSES: u32 = 0x0000_4000;

    const NIM_ADD: u32 = 0;
    const NIM_MODIFY: u32 = 1;
    const NIM_DELETE: u32 = 2;
    const NIM_SETVERSION: u32 = 4;
    const NOTIFYICON_VERSION_4: u32 = 4;
    const NIF_MESSAGE: u32 = 0x01;
    const NIF_ICON: u32 = 0x02;
    const NIF_TIP: u32 = 0x04;
    const NIF_INFO: u32 = 0x10;
    const NIF_SHOWTIP: u32 = 0x80;
    const NIIF_INFO: u32 = 0x01;
    const MSGFLT_ALLOW: u32 = 1;
    const MF_STRING: u32 = 0x0000;
    const MF_SEPARATOR: u32 = 0x0800;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_RETURNCMD: u32 = 0x0100;
    const TPM_NONOTIFY: u32 = 0x0080;

    const MB_OK: u32 = 0x0000;
    const MB_YESNO: u32 = 0x0004;
    const MB_ICONINFORMATION: u32 = 0x0040;
    const MB_ICONWARNING: u32 = 0x0030;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;
    const IDYES: i32 = 6;

    const TRANSPARENT: i32 = 1;
    const PS_SOLID: i32 = 0;
    const FW_NORMAL: i32 = 400;
    const FW_SEMIBOLD: i32 = 600;
    const FW_BOLD: i32 = 700;
    const DEFAULT_CHARSET: u32 = 1;
    const CLEARTYPE_QUALITY: u32 = 5;
    const DEFAULT_PITCH: u32 = 0;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_CAPTION_COLOR: u32 = 35;

    const TIMER_REFRESH_ID: usize = 1;
    const TIMER_CANVAS_ID: usize = 2;
    const TIMER_TRAY_RETRY_ID: usize = 3;

    // Logical client dimensions (96 DPI)
    const CLIENT_W: i32 = 660;
    const CLIENT_H: i32 = 568;

    // Control IDs
    const ID_TAB_MAIN: u16 = 100;
    const ID_TAB_SETTINGS: u16 = 101;
    const ID_TAB_TEST: u16 = 102;

    // Main tab buttons
    const ID_BTN_CLOAK: u16 = 120;
    const ID_BTN_UNCLOAK: u16 = 121;
    const ID_BTN_INSTALL_DEPS: u16 = 122;
    const ID_BTN_OPTIMIZE_BT: u16 = 123;
    const ID_BTN_RECHECK_BT: u16 = 124;
    const ID_BTN_POWER_OFF: u16 = 125;
    const ID_BTN_CHECK_UPDATE: u16 = 126;
    const ID_BTN_REATTACH: u16 = 127;
    const ID_BTN_TRAY: u16 = 128;
    const ID_BTN_QUIT: u16 = 129;
    const ID_BTN_CONFIG_AUDIO: u16 = 130;

    // Settings tab controls
    const ID_CMB_LANG: u16 = 200;
    const ID_CHK_ENABLED: u16 = 201;
    const ID_CHK_AUTO_ATTACH: u16 = 202;
    const ID_CHK_SYNTH_MAC: u16 = 203;
    const ID_CHK_HIDHIDE: u16 = 204;
    const ID_CHK_KEEPALIVE: u16 = 205;
    const ID_CHK_STARTUP: u16 = 206;
    const ID_CHK_MIN_TRAY: u16 = 207;
    const ID_CHK_AUTO_UPDATES: u16 = 208;
    const ID_CMB_IDLE_OFF: u16 = 209;
    const ID_CMB_TRIG_CAP: u16 = 210;
    const ID_CMB_LIGHTBAR: u16 = 211;
    const ID_CMB_LED_BRIGHT: u16 = 212;
    const ID_CHK_SPEAKER: u16 = 213;
    const ID_CHK_MUTE_SILENT: u16 = 214;
    const ID_CHK_MIC_DUPLEX: u16 = 215;
    const ID_CHK_DOUBLE_0X39: u16 = 216;
    const ID_CHK_FOOTSTEP_BOOST: u16 = 217;
    const ID_SLD_HAPTICS: u16 = 218;
    const ID_CHK_WEAK_BT: u16 = 219;
    const ID_CMB_BT_BUF: u16 = 220;
    const ID_CMB_MAX_LAT: u16 = 221;
    const ID_BTN_RESET: u16 = 222;
    const ID_BTN_LOW_LAT: u16 = 223;
    const ID_CMB_IDLE_LIGHTBAR: u16 = 224;

    // Test tab controls
    const ID_TEST_CMB_L2: u16 = 301;
    const ID_TEST_CMB_R2: u16 = 302;
    const ID_TEST_BTN_APPLY_TRIG: u16 = 303;
    const ID_TEST_BTN_CLEAR_TRIG: u16 = 304;
    const ID_TEST_BTN_CHIME: u16 = 305;
    const ID_TEST_BTN_HAPTICS: u16 = 306;
    const ID_TEST_BTN_FOOTSTEPS: u16 = 307;
    const ID_TEST_BTN_RUMBLE: u16 = 308;
    const ID_TEST_BTN_LIGHTBAR: u16 = 310;

    // Tray menu IDs
    const ID_TRAY_SHOW: u32 = 401;
    const ID_TRAY_UPDATE: u32 = 402;
    const ID_TRAY_REATTACH: u32 = 403;
    const ID_TRAY_POWER_OFF: u32 = 404;
    const ID_TRAY_QUIT: u32 = 405;
    const ID_TRAY_CONFIG_AUDIO: u32 = 406;

    // Dark-mode palette (COLORREF = 0x00BBGGRR)
    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    const RGB_BG: u32 = rgb(24, 27, 33);
    const RGB_CARD: u32 = rgb(33, 37, 45);
    const RGB_CARD_BORDER: u32 = rgb(52, 59, 72);
    const RGB_CTRL_BG: u32 = rgb(43, 48, 59);
    const RGB_TEXT: u32 = rgb(235, 240, 248);
    const RGB_MUTED: u32 = rgb(148, 162, 184);
    const RGB_ACCENT: u32 = rgb(64, 158, 255);
    const RGB_OK: u32 = rgb(72, 214, 138);
    const RGB_WARN: u32 = rgb(255, 178, 56);
    const RGB_ERR: u32 = rgb(255, 102, 102);

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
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
        wparam: Wparam,
        lparam: Lparam,
        time: u32,
        pt: Point,
    }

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
    struct InitCommonControlsEx {
        dw_size: u32,
        dw_icc: u32,
    }

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: Hwnd,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: Hicon,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: Hicon,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Hinstance;
        fn GetProcAddress(hmod: Hinstance, name: *const u8) -> *const c_void;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn RegisterWindowMessageW(lpString: *const u16) -> u32;
        fn FindWindowW(lpClassName: *const u16, lpWindowName: *const u16) -> Hwnd;
        fn ChangeWindowMessageFilterEx(
            hwnd: Hwnd,
            message: u32,
            action: u32,
            pChangeFilterStruct: *mut c_void,
        ) -> i32;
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
        fn AdjustWindowRectEx(lpRect: *mut Rect, dwStyle: u32, bMenu: i32, dwExStyle: u32) -> i32;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
        fn GetMessageW(lpMsg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn IsDialogMessageW(hDlg: Hwnd, lpMsg: *const Msg) -> i32;
        fn TranslateMessage(lpMsg: *const Msg) -> i32;
        fn DispatchMessageW(lpMsg: *const Msg) -> Lresult;
        fn PostQuitMessage(code: i32);
        fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> i32;
        fn EnableWindow(hwnd: Hwnd, enable: i32) -> i32;
        fn SetWindowPos(
            hwnd: Hwnd,
            insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn SetWindowLongPtrW(hwnd: Hwnd, idx: i32, new_val: isize) -> isize;
        fn GetWindowLongPtrW(hwnd: Hwnd, idx: i32) -> isize;
        fn SetTimer(hwnd: Hwnd, id: usize, elapse_ms: u32, cb: *const c_void) -> usize;
        fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
        fn LoadCursorW(hinst: Hinstance, name: *const u16) -> Hcursor;
        fn LoadImageW(
            hinst: Hinstance,
            name: *const u16,
            r#type: u32,
            cx: i32,
            cy: i32,
            fuLoad: u32,
        ) -> Hicon;
        fn GetSystemMetrics(nIndex: i32) -> i32;
        fn CreatePopupMenu() -> Hmenu;
        fn AppendMenuW(hMenu: Hmenu, flags: u32, id: usize, text: *const u16) -> i32;
        fn TrackPopupMenu(
            hMenu: Hmenu,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            hwnd: Hwnd,
            rect: *const Rect,
        ) -> i32;
        fn DestroyMenu(hMenu: Hmenu) -> i32;
        fn GetCursorPos(pt: *mut Point) -> i32;
        fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, utype: u32) -> i32;
        fn InvalidateRect(hwnd: Hwnd, rect: *const Rect, erase: i32) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn FillRect(hdc: Hdc, rect: *const Rect, hbr: Hbrush) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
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
        fn CreateSolidBrush(color: u32) -> Hbrush;
        fn CreatePen(style: i32, width: i32, color: u32) -> Hgdiobj;
        fn SelectObject(hdc: Hdc, h: Hgdiobj) -> Hgdiobj;
        fn DeleteObject(h: Hgdiobj) -> i32;
        fn SetTextColor(hdc: Hdc, color: u32) -> u32;
        fn SetBkColor(hdc: Hdc, color: u32) -> u32;
        fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
        fn RoundRect(
            hdc: Hdc,
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
            width: i32,
            height: i32,
        ) -> i32;
        fn MoveToEx(hdc: Hdc, x: i32, y: i32, lppt: *mut Point) -> i32;
        fn LineTo(hdc: Hdc, x: i32, y: i32) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dwMessage: u32, lpData: *const NotifyIconDataW) -> i32;
    }

    #[link(name = "comctl32")]
    extern "system" {
        fn InitCommonControlsEx(picce: *const InitCommonControlsEx) -> i32;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: Hwnd,
            attr: u32,
            pvAttr: *const c_void,
            cbAttr: u32,
        ) -> i32;
    }

    #[link(name = "uxtheme")]
    extern "system" {
        fn SetWindowTheme(hwnd: Hwnd, subApp: *const u16, subIdList: *const u16) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn copy_wide_fixed(s: &str, dst: &mut [u16]) {
        dst.fill(0);
        if dst.is_empty() {
            return;
        }
        let max_chars = dst.len() - 1;
        for (i, ch) in OsStr::new(s).encode_wide().take(max_chars).enumerate() {
            dst[i] = ch;
        }
    }

    #[inline]
    fn scale_px(v: i32, dpi: u32) -> i32 {
        ((v as i64 * dpi as i64) + 48) as i32 / 96
    }

    unsafe fn query_dpi_for_window(hwnd: Hwnd) -> u32 {
        let u32_mod = GetModuleHandleW(wide("user32.dll").as_ptr());
        if !u32_mod.is_null() {
            let p = GetProcAddress(u32_mod, b"GetDpiForWindow\0".as_ptr());
            if !p.is_null() {
                let f: unsafe extern "system" fn(Hwnd) -> u32 = std::mem::transmute(p);
                let d = f(hwnd);
                if d >= 72 {
                    return d;
                }
            }
        }
        96
    }

    unsafe fn calc_outer_window_size(style: u32, dpi: u32) -> (i32, i32) {
        let mut rc = Rect {
            left: 0,
            top: 0,
            right: scale_px(CLIENT_W, dpi),
            bottom: scale_px(CLIENT_H, dpi),
        };
        let u32_mod = GetModuleHandleW(wide("user32.dll").as_ptr());
        let mut adjusted = false;
        if !u32_mod.is_null() {
            let p = GetProcAddress(u32_mod, b"AdjustWindowRectExForDpi\0".as_ptr());
            if !p.is_null() {
                let f: unsafe extern "system" fn(*mut Rect, u32, i32, u32, u32) -> i32 =
                    std::mem::transmute(p);
                if f(&mut rc, style, 0, 0, dpi) != 0 {
                    adjusted = true;
                }
            }
        }
        if !adjusted {
            AdjustWindowRectEx(&mut rc, style, 0, 0);
        }
        (rc.right - rc.left, rc.bottom - rc.top)
    }

    #[derive(Clone, Copy)]
    enum FontKind {
        Title,
        Section,
        Ui,
        Bold,
        Small,
    }

    #[derive(Clone, Copy)]
    struct LayoutItem {
        hwnd: Hwnd,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        font: FontKind,
    }

    #[derive(Clone, Copy)]
    enum MainAction {
        Cloak,
        Uncloak,
        Reattach,
        RecheckBt,
        PowerOff,
        ConfigureAudio,
    }

    struct UpdateProgress {
        pct: u8,
        stage: DownloadStage,
        downloaded: u64,
        total: u64,
        version: String,
    }

    struct AsyncInbox {
        update_check: Option<(bool, Result<UpdateCheckOutcome, String>)>,
        update_dl: Option<Result<String, String>>,
        update_progress: Option<UpdateProgress>,
        driver_res: Option<Result<DriverInstallOutcome, String>>,
        action_modal: Option<(String, Result<String, String>)>,
    }

    struct UiState {
        mgr: Arc<BridgeManager>,
        alive: Arc<AtomicBool>,
        inbox: Arc<Mutex<AsyncInbox>>,
        dpi: u32,
        lang: Lang,
        active_tab: u8,
        // Fonts
        font_title: Hfont,
        font_section: Hfont,
        font_ui: Hfont,
        font_bold: Hfont,
        font_small: Hfont,
        // Brushes
        br_bg: Hbrush,
        br_card: Hbrush,
        br_ctrl: Hbrush,
        // Icons
        icon_big: Hicon,
        icon_small: Hicon,
        // Tray & async action flags
        tray_added: bool,
        tray_balloon_shown: bool,
        taskbar_created_msg: u32,
        last_tray_tip: String,
        driver_install_in_progress: bool,
        action_in_progress: bool,
        silent_upgraded: bool,
        // Diff caches to avoid 500ms SetWindowTextW flicker
        text_cache: HashMap<usize, String>,
        enable_cache: HashMap<usize, bool>,
        // Color role tags for WM_CTLCOLORSTATIC
        section_labels: Vec<Hwnd>,
        muted_labels: Vec<Hwnd>,
        card_static_ctrls: Vec<Hwnd>,
        card_bg_ctrls: Vec<Hwnd>,
        layout_items: Vec<LayoutItem>,

        // Shared chrome
        lbl_app_title: Hwnd,
        btn_tab_main: Hwnd,
        btn_tab_settings: Hwnd,
        btn_tab_test: Hwnd,
        lbl_footer_status: Hwnd,
        lbl_update_status: Hwnd,
        pb_update: Hwnd,
        update_in_progress: bool,
        btn_quit: Hwnd,

        // Tab containers
        main_ctrls: Vec<Hwnd>,
        settings_ctrls: Vec<Hwnd>,
        test_ctrls: Vec<Hwnd>,

        // Tab 0 (Main)
        hdr_conn: Hwnd,
        lbl_conn_badge: Hwnd,
        lbl_pad_model: Hwnd,
        lbl_audio_jack: Hwnd,
        lbl_vusb_state: Hwnd,
        lbl_stream_state: Hwnd,
        lbl_hidhide_state: Hwnd,
        btn_cloak: Hwnd,
        btn_uncloak: Hwnd,

        hdr_drivers: Hwnd,
        btn_install_deps: Hwnd,
        lbl_drivers_row: Hwnd,
        lbl_opus_row: Hwnd,
        lbl_steam_tip: Hwnd,

        hdr_metrics: Hwnd,
        lbl_poll_row: Hwnd,
        lbl_tx_row: Hwnd,
        lbl_pkts_row: Hwnd,

        hdr_bt: Hwnd,
        lbl_bt_grade: Hwnd,
        lbl_bt_adapter: Hwnd,
        lbl_bt_stats: Hwnd,
        lbl_bt_advice: Hwnd,
        btn_optimize_bt: Hwnd,
        btn_recheck_bt: Hwnd,
        btn_power_off: Hwnd,

        btn_check_update: Hwnd,
        btn_config_audio: Hwnd,
        btn_reattach: Hwnd,
        btn_tray: Hwnd,

        // Live color states on Main tab
        conn_badge_color: u32,
        hidhide_color: u32,
        bt_grade_color: u32,
        bt_advice_color: u32,

        // Tab 1 (Settings — 4 grouped cards)
        hdr_grp_system: Hwnd,
        lbl_lang: Hwnd,
        cmb_lang: Hwnd,
        chk_enabled: Hwnd,
        chk_auto_attach: Hwnd,
        chk_synth_mac: Hwnd,
        chk_hidhide: Hwnd,
        chk_keepalive: Hwnd,
        chk_startup: Hwnd,
        chk_min_tray: Hwnd,
        chk_auto_updates: Hwnd,

        hdr_grp_triggers: Hwnd,
        lbl_idle_off: Hwnd,
        cmb_idle_off: Hwnd,
        lbl_trig_cap: Hwnd,
        cmb_trig_cap: Hwnd,
        lbl_lightbar: Hwnd,
        cmb_lightbar: Hwnd,
        lbl_idle_lightbar: Hwnd,
        cmb_idle_lightbar: Hwnd,
        lbl_led_bright: Hwnd,
        cmb_led_bright: Hwnd,

        hdr_grp_audio: Hwnd,
        chk_speaker: Hwnd,
        chk_mute_silent: Hwnd,
        chk_mic_duplex: Hwnd,
        chk_double_0x39: Hwnd,
        chk_footstep_boost: Hwnd,
        lbl_gain: Hwnd,
        sld_haptics: Hwnd,
        lbl_quad_tip: Hwnd,

        hdr_grp_latency: Hwnd,
        chk_weak_bt: Hwnd,
        lbl_bt_buf: Hwnd,
        cmb_bt_buf: Hwnd,
        lbl_max_lat: Hwnd,
        cmb_max_lat: Hwnd,
        btn_reset: Hwnd,
        btn_low_lat: Hwnd,

        // Tab 2 (Test)
        pad_canvas: Hwnd,
        hdr_test_trig: Hwnd,
        lbl_test_l2: Hwnd,
        cmb_test_l2: Hwnd,
        lbl_test_r2: Hwnd,
        cmb_test_r2: Hwnd,
        btn_test_apply_trig: Hwnd,
        btn_test_clear_trig: Hwnd,
        hdr_test_sound: Hwnd,
        btn_test_chime: Hwnd,
        btn_test_haptics: Hwnd,
        btn_test_footsteps: Hwnd,
        btn_test_rumble: Hwnd,
        btn_test_lightbar: Hwnd,
        lbl_test_opus_tip: Hwnd,
    }

    impl UiState {
        unsafe fn create_fonts(dpi: u32) -> (Hfont, Hfont, Hfont, Hfont, Hfont) {
            let face = wide("Segoe UI");
            let mk = |pt: i32, weight: i32| {
                CreateFontW(
                    -scale_px(pt, dpi),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    0,
                    0,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH,
                    face.as_ptr(),
                )
            };
            (
                mk(16, FW_BOLD),
                mk(11, FW_BOLD),
                mk(13, FW_NORMAL),
                mk(13, FW_SEMIBOLD),
                mk(11, FW_NORMAL),
            )
        }

        unsafe fn new(mgr: Arc<BridgeManager>, h_inst: Hinstance, dpi: u32) -> Self {
            let lang = Lang::from_code(&mgr.settings().language);
            let (font_title, font_section, font_ui, font_bold, font_small) = Self::create_fonts(dpi);
            let sm_cx = GetSystemMetrics(SM_CXSMICON).max(16);
            let sm_cy = GetSystemMetrics(SM_CYSMICON).max(16);
            let big_cx = GetSystemMetrics(SM_CXICON).max(32);
            let big_cy = GetSystemMetrics(SM_CYICON).max(32);
            let icon_big = LoadImageW(
                h_inst,
                IDI_APP_ICON as *const u16,
                IMAGE_ICON,
                big_cx,
                big_cy,
                LR_DEFAULTCOLOR | LR_SHARED,
            );
            let icon_small = LoadImageW(
                h_inst,
                IDI_APP_ICON as *const u16,
                IMAGE_ICON,
                sm_cx,
                sm_cy,
                LR_DEFAULTCOLOR | LR_SHARED,
            );

            Self {
                mgr,
                alive: Arc::new(AtomicBool::new(true)),
                inbox: Arc::new(Mutex::new(AsyncInbox {
                    update_check: None,
                    update_dl: None,
                    update_progress: None,
                    driver_res: None,
                    action_modal: None,
                })),
                dpi,
                lang,
                active_tab: 0,
                font_title,
                font_section,
                font_ui,
                font_bold,
                font_small,
                br_bg: CreateSolidBrush(RGB_BG),
                br_card: CreateSolidBrush(RGB_CARD),
                br_ctrl: CreateSolidBrush(RGB_CTRL_BG),
                icon_big,
                icon_small,
                tray_added: false,
                tray_balloon_shown: false,
                taskbar_created_msg: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                last_tray_tip: String::new(),
                driver_install_in_progress: false,
                action_in_progress: false,
                silent_upgraded: false,
                text_cache: HashMap::new(),
                enable_cache: HashMap::new(),
                section_labels: Vec::new(),
                muted_labels: Vec::new(),
                card_static_ctrls: Vec::new(),
                card_bg_ctrls: Vec::new(),
                layout_items: Vec::new(),
                lbl_app_title: null_mut(),
                btn_tab_main: null_mut(),
                btn_tab_settings: null_mut(),
                btn_tab_test: null_mut(),
                lbl_footer_status: null_mut(),
                lbl_update_status: null_mut(),
                pb_update: null_mut(),
                update_in_progress: false,
                btn_quit: null_mut(),
                main_ctrls: Vec::new(),
                settings_ctrls: Vec::new(),
                test_ctrls: Vec::new(),
                hdr_conn: null_mut(),
                lbl_conn_badge: null_mut(),
                lbl_pad_model: null_mut(),
                lbl_audio_jack: null_mut(),
                lbl_vusb_state: null_mut(),
                lbl_stream_state: null_mut(),
                lbl_hidhide_state: null_mut(),
                btn_cloak: null_mut(),
                btn_uncloak: null_mut(),
                hdr_drivers: null_mut(),
                btn_install_deps: null_mut(),
                lbl_drivers_row: null_mut(),
                lbl_opus_row: null_mut(),
                lbl_steam_tip: null_mut(),
                hdr_metrics: null_mut(),
                lbl_poll_row: null_mut(),
                lbl_tx_row: null_mut(),
                lbl_pkts_row: null_mut(),
                hdr_bt: null_mut(),
                lbl_bt_grade: null_mut(),
                lbl_bt_adapter: null_mut(),
                lbl_bt_stats: null_mut(),
                lbl_bt_advice: null_mut(),
                btn_optimize_bt: null_mut(),
                btn_recheck_bt: null_mut(),
                btn_power_off: null_mut(),
                btn_check_update: null_mut(),
                btn_config_audio: null_mut(),
                btn_reattach: null_mut(),
                btn_tray: null_mut(),
                conn_badge_color: RGB_MUTED,
                hidhide_color: RGB_MUTED,
                bt_grade_color: RGB_OK,
                bt_advice_color: RGB_MUTED,
                hdr_grp_system: null_mut(),
                lbl_lang: null_mut(),
                cmb_lang: null_mut(),
                chk_enabled: null_mut(),
                chk_auto_attach: null_mut(),
                chk_synth_mac: null_mut(),
                chk_hidhide: null_mut(),
                chk_keepalive: null_mut(),
                chk_startup: null_mut(),
                chk_min_tray: null_mut(),
                chk_auto_updates: null_mut(),
                hdr_grp_triggers: null_mut(),
                lbl_idle_off: null_mut(),
                cmb_idle_off: null_mut(),
                lbl_trig_cap: null_mut(),
                cmb_trig_cap: null_mut(),
                lbl_lightbar: null_mut(),
                cmb_lightbar: null_mut(),
                lbl_idle_lightbar: null_mut(),
                cmb_idle_lightbar: null_mut(),
                lbl_led_bright: null_mut(),
                cmb_led_bright: null_mut(),
                hdr_grp_audio: null_mut(),
                chk_speaker: null_mut(),
                chk_mute_silent: null_mut(),
                chk_mic_duplex: null_mut(),
                chk_double_0x39: null_mut(),
                chk_footstep_boost: null_mut(),
                lbl_gain: null_mut(),
                sld_haptics: null_mut(),
                lbl_quad_tip: null_mut(),
                hdr_grp_latency: null_mut(),
                chk_weak_bt: null_mut(),
                lbl_bt_buf: null_mut(),
                cmb_bt_buf: null_mut(),
                lbl_max_lat: null_mut(),
                cmb_max_lat: null_mut(),
                btn_reset: null_mut(),
                btn_low_lat: null_mut(),
                pad_canvas: null_mut(),
                hdr_test_trig: null_mut(),
                lbl_test_l2: null_mut(),
                cmb_test_l2: null_mut(),
                lbl_test_r2: null_mut(),
                cmb_test_r2: null_mut(),
                btn_test_apply_trig: null_mut(),
                btn_test_clear_trig: null_mut(),
                hdr_test_sound: null_mut(),
                btn_test_chime: null_mut(),
                btn_test_haptics: null_mut(),
                btn_test_footsteps: null_mut(),
                btn_test_rumble: null_mut(),
                btn_test_lightbar: null_mut(),
                lbl_test_opus_tip: null_mut(),
            }
        }

        fn font_for(&self, k: FontKind) -> Hfont {
            match k {
                FontKind::Title => self.font_title,
                FontKind::Section => self.font_section,
                FontKind::Ui => self.font_ui,
                FontKind::Bold => self.font_bold,
                FontKind::Small => self.font_small,
            }
        }

        unsafe fn set_text(&mut self, hwnd: Hwnd, text: &str) {
            if hwnd.is_null() {
                return;
            }
            let key = hwnd as usize;
            if self.text_cache.get(&key).map(|s| s.as_str()) == Some(text) {
                return;
            }
            SetWindowTextW(hwnd, wide(text).as_ptr());
            self.text_cache.insert(key, text.to_string());
        }

        unsafe fn set_enabled(&mut self, hwnd: Hwnd, en: bool) {
            if hwnd.is_null() {
                return;
            }
            let key = hwnd as usize;
            if self.enable_cache.get(&key) == Some(&en) {
                return;
            }
            EnableWindow(hwnd, if en { 1 } else { 0 });
            self.enable_cache.insert(key, en);
        }

        unsafe fn set_dpi(&mut self, new_dpi: u32) {
            if new_dpi < 72 || self.dpi == new_dpi {
                return;
            }
            self.dpi = new_dpi;
            let (ft, fs, fu, fb, fsm) = Self::create_fonts(new_dpi);
            let old_ft = std::mem::replace(&mut self.font_title, ft);
            let old_fs = std::mem::replace(&mut self.font_section, fs);
            let old_fu = std::mem::replace(&mut self.font_ui, fu);
            let old_fb = std::mem::replace(&mut self.font_bold, fb);
            let old_fsm = std::mem::replace(&mut self.font_small, fsm);

            for item in &self.layout_items {
                if !item.hwnd.is_null() {
                    SetWindowPos(
                        item.hwnd,
                        null_mut(),
                        scale_px(item.x, new_dpi),
                        scale_px(item.y, new_dpi),
                        scale_px(item.w, new_dpi),
                        scale_px(item.h, new_dpi),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    SendMessageW(item.hwnd, WM_SETFONT, self.font_for(item.font) as usize, 1);
                }
            }
            DeleteObject(old_ft);
            DeleteObject(old_fs);
            DeleteObject(old_fu);
            DeleteObject(old_fb);
            DeleteObject(old_fsm);
            set_pad_canvas_dpi(self.pad_canvas, new_dpi);
        }
    }

    impl Drop for UiState {
        fn drop(&mut self) {
            self.alive.store(false, Ordering::SeqCst);
            unsafe {
                DeleteObject(self.font_title);
                DeleteObject(self.font_section);
                DeleteObject(self.font_ui);
                DeleteObject(self.font_bold);
                DeleteObject(self.font_small);
                DeleteObject(self.br_bg);
                DeleteObject(self.br_card);
                DeleteObject(self.br_ctrl);
            }
        }
    }

    unsafe fn apply_dark_theme(hwnd: Hwnd, theme: &str) {
        let t = wide(theme);
        let _ = SetWindowTheme(hwnd, t.as_ptr(), null());
    }

    unsafe fn create_ctrl(
        st: &mut UiState,
        parent: Hwnd,
        h_inst: Hinstance,
        class: &str,
        text: &str,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: u16,
        font_kind: FontKind,
    ) -> Hwnd {
        let hwnd = CreateWindowExW(
            0,
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            scale_px(x, st.dpi),
            scale_px(y, st.dpi),
            scale_px(w, st.dpi),
            scale_px(h, st.dpi),
            parent,
            id as usize as Hmenu,
            h_inst,
            null_mut(),
        );
        if !hwnd.is_null() {
            SendMessageW(hwnd, WM_SETFONT, st.font_for(font_kind) as usize, 1);
            st.layout_items.push(LayoutItem {
                hwnd,
                x,
                y,
                w,
                h,
                font: font_kind,
            });
            st.text_cache.insert(hwnd as usize, text.to_string());
        }
        hwnd
    }

    unsafe fn set_combo_items(cmb: Hwnd, items: &[&str], selected: usize) {
        SendMessageW(cmb, CB_RESETCONTENT, 0, 0);
        for it in items {
            let w = wide(it);
            SendMessageW(cmb, CB_ADDSTRING, 0, w.as_ptr() as isize);
        }
        SendMessageW(cmb, CB_SETCURSEL, selected.min(items.len().saturating_sub(1)), 0);
    }

    unsafe fn get_check(hwnd: Hwnd) -> bool {
        SendMessageW(hwnd, BM_GETCHECK, 0, 0) as usize == BST_CHECKED
    }

    unsafe fn set_check(hwnd: Hwnd, on: bool) {
        SendMessageW(hwnd, BM_SETCHECK, if on { BST_CHECKED } else { BST_UNCHECKED }, 0);
    }

    unsafe fn get_combo(hwnd: Hwnd) -> usize {
        let r = SendMessageW(hwnd, CB_GETCURSEL, 0, 0);
        if r < 0 { 0 } else { r as usize }
    }

    unsafe fn make_tray_data(hwnd: Hwnd, st: &UiState) -> NotifyIconDataW {
        let mut nid: NotifyIconDataW = zeroed();
        nid.cb_size = size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = 1;
        nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        nid.u_callback_message = WM_TRAYICON;
        nid.h_icon = if !st.icon_small.is_null() {
            st.icon_small
        } else {
            st.icon_big
        };
        copy_wide_fixed(&format!("DualSense Bridge v{APP_VERSION}"), &mut nid.sz_tip);
        nid
    }

    unsafe fn add_tray_icon(hwnd: Hwnd, st: &mut UiState) -> bool {
        let nid = make_tray_data(hwnd, st);
        let ok = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
        if ok {
            let mut ver: NotifyIconDataW = zeroed();
            ver.cb_size = size_of::<NotifyIconDataW>() as u32;
            ver.hwnd = hwnd;
            ver.u_id = 1;
            ver.u_timeout_or_version = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &ver);
        }
        st.tray_added = ok;
        st.last_tray_tip.clear();
        ok
    }

    unsafe fn show_tray_balloon(hwnd: Hwnd, st: &UiState, title: &str, body: &str) {
        if !st.tray_added {
            return;
        }
        let mut nid = make_tray_data(hwnd, st);
        nid.u_flags |= NIF_INFO;
        nid.dw_info_flags = NIIF_INFO;
        copy_wide_fixed(title, &mut nid.sz_info_title);
        copy_wide_fixed(body, &mut nid.sz_info);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }

    unsafe fn update_tray_tooltip(hwnd: Hwnd, st: &mut UiState, text: &str) {
        if !st.tray_added || st.last_tray_tip == text {
            return;
        }
        st.last_tray_tip = text.to_string();
        let mut nid = make_tray_data(hwnd, st);
        nid.u_flags = NIF_TIP | NIF_SHOWTIP;
        copy_wide_fixed(text, &mut nid.sz_tip);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }

    unsafe fn remove_tray_icon(hwnd: Hwnd, st: &mut UiState) {
        if !st.tray_added {
            return;
        }
        let mut nid: NotifyIconDataW = zeroed();
        nid.cb_size = size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = 1;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        st.tray_added = false;
        st.last_tray_tip.clear();
    }

    unsafe fn show_main_window(hwnd: Hwnd, st: &mut UiState) {
        ShowWindow(hwnd, SW_RESTORE);
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        UpdateWindow(hwnd);
        SetTimer(hwnd, TIMER_REFRESH_ID, 500, null());
        if st.active_tab == 2 {
            SetTimer(hwnd, TIMER_CANVAS_ID, 33, null());
        }
        refresh_live_status(hwnd, st);
    }

    unsafe fn hide_to_tray(hwnd: Hwnd, st: &mut UiState) {
        if !st.tray_added {
            add_tray_icon(hwnd, st);
        }
        KillTimer(hwnd, TIMER_REFRESH_ID);
        KillTimer(hwnd, TIMER_CANVAS_ID);
        ShowWindow(hwnd, SW_HIDE);
        if !st.tray_balloon_shown {
            st.tray_balloon_shown = true;
            let tr = strings(st.lang);
            show_tray_balloon(hwnd, st, tr.tray_balloon_title, tr.tray_balloon_body);
        }
    }

    unsafe fn show_tray_menu(hwnd: Hwnd, ptr: *mut UiState) {
        let lang = if ptr.is_null() { Lang::En } else { (*ptr).lang };
        let tr = strings(lang);
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, ID_TRAY_SHOW as usize, wide(tr.tray_open).as_ptr());
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_UPDATE as usize,
            wide(tr.tray_check_updates).as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_CONFIG_AUDIO as usize,
            wide(tr.tray_config_audio).as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_REATTACH as usize,
            wide(tr.tray_reattach).as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_POWER_OFF as usize,
            wide(tr.tray_power_off).as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, ID_TRAY_QUIT as usize, wide(tr.tray_quit).as_ptr());

        let mut pt = Point { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        // Never hold `&mut UiState` live across TrackPopupMenu modal message loop!
        let cmd = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        ) as u32;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);

        if ptr.is_null() {
            return;
        }
        match cmd {
            ID_TRAY_SHOW => show_main_window(hwnd, &mut *ptr),
            ID_TRAY_UPDATE => {
                let st = &mut *ptr;
                show_main_window(hwnd, st);
                spawn_update_check(hwnd, st, false);
            }
            ID_TRAY_CONFIG_AUDIO => {
                spawn_main_action(hwnd, &mut *ptr, MainAction::ConfigureAudio);
            }
            ID_TRAY_REATTACH => {
                spawn_main_action(hwnd, &mut *ptr, MainAction::Reattach);
            }
            ID_TRAY_POWER_OFF => {
                spawn_main_action(hwnd, &mut *ptr, MainAction::PowerOff);
            }
            ID_TRAY_QUIT => {
                {
                    let st = &mut *ptr;
                    remove_tray_icon(hwnd, st);
                }
                DestroyWindow(hwnd);
            }
            _ => {}
        }
    }

    /// Populates all static text & dropdown items for the selected `Lang` without restarting!
    unsafe fn apply_language(hwnd: Hwnd, st: &mut UiState) {
        let lang = st.lang;
        let tr = strings(lang);
        let s = st.mgr.settings();

        st.set_text(st.btn_tab_main, tr.tab_main);
        st.set_text(st.btn_tab_settings, tr.tab_settings);
        st.set_text(st.btn_tab_test, tr.tab_test);
        st.set_text(st.btn_quit, tr.btn_quit);

        // Main tab headers & buttons
        st.set_text(st.hdr_conn, tr.card_connection);
        st.set_text(st.btn_cloak, tr.btn_cloak_bt);
        st.set_text(st.btn_uncloak, tr.btn_uncloak);
        st.set_text(st.hdr_drivers, tr.card_drivers);
        st.set_text(st.lbl_steam_tip, tr.tip_steam_input);
        st.set_text(st.hdr_metrics, tr.card_metrics);
        st.set_text(st.hdr_bt, tr.card_bt_checker);
        st.set_text(st.btn_recheck_bt, tr.btn_recheck_bt);
        st.set_text(st.btn_power_off, tr.btn_power_off);
        st.set_text(
            st.btn_check_update,
            if UPDATE_BUSY.load(Ordering::Relaxed) {
                tr.btn_checking_updates
            } else {
                tr.btn_check_updates
            },
        );
        st.set_text(st.btn_config_audio, tr.btn_config_audio);
        st.set_text(st.btn_reattach, tr.btn_reconnect);
        st.set_text(st.btn_tray, tr.btn_minimize_tray);

        // Settings tab grouped cards
        st.set_text(st.hdr_grp_system, tr.grp_system);
        st.set_text(st.lbl_lang, tr.lbl_language);
        st.set_text(st.chk_enabled, tr.chk_bridge_enabled);
        st.set_text(st.chk_auto_attach, tr.chk_auto_attach);
        st.set_text(st.chk_synth_mac, tr.chk_synthetic_mac);
        st.set_text(st.chk_hidhide, tr.chk_hidhide_auto);
        st.set_text(st.chk_keepalive, tr.chk_keepalive);
        st.set_text(st.chk_startup, tr.chk_start_windows);
        st.set_text(st.chk_min_tray, tr.chk_min_tray);
        st.set_text(st.chk_auto_updates, tr.chk_auto_updates);

        st.set_text(st.hdr_grp_triggers, tr.grp_triggers_led);
        st.set_text(st.lbl_idle_off, tr.lbl_idle_off);
        st.set_text(st.lbl_trig_cap, tr.lbl_trigger_cap);
        st.set_text(st.lbl_lightbar, tr.lbl_lightbar);
        st.set_text(st.lbl_idle_lightbar, tr.lbl_idle_lightbar);
        st.set_text(st.lbl_led_bright, tr.lbl_led_bright);

        st.set_text(st.hdr_grp_audio, tr.grp_audio_haptics);
        st.set_text(st.chk_speaker, tr.chk_speaker);
        st.set_text(st.chk_mute_silent, tr.chk_mute_silent);
        st.set_text(st.chk_mic_duplex, tr.chk_mic_duplex);
        st.set_text(st.chk_double_0x39, tr.chk_double_0x39);
        st.set_text(st.chk_footstep_boost, tr.chk_footstep_boost);
        st.set_text(st.lbl_quad_tip, tr.tip_quadraphonic);

        st.set_text(st.hdr_grp_latency, tr.grp_latency_bt);
        st.set_text(st.chk_weak_bt, tr.chk_weak_bt_mode);
        st.set_text(st.lbl_bt_buf, tr.lbl_bt_buffer);
        st.set_text(st.lbl_max_lat, tr.lbl_max_lat);
        st.set_text(st.btn_reset, tr.btn_reset_defaults);
        st.set_text(st.btn_low_lat, tr.btn_low_lat_preset);

        // Repopulate Settings dropdowns in active language preserving current selections
        populate_settings_combos(st, &s);

        // Test tab
        st.set_text(st.hdr_test_trig, tr.grp_test_triggers);
        st.set_text(st.btn_test_apply_trig, tr.btn_apply_triggers);
        st.set_text(st.btn_test_clear_trig, tr.btn_release_triggers);
        st.set_text(st.hdr_test_sound, tr.grp_test_sound);
        st.set_text(st.btn_test_chime, tr.btn_test_chime);
        st.set_text(st.btn_test_haptics, tr.btn_test_haptics);
        st.set_text(st.btn_test_footsteps, tr.btn_test_footsteps);
        st.set_text(st.btn_test_rumble, tr.btn_test_rumble);
        st.set_text(st.btn_test_lightbar, tr.btn_test_lightbar);
        st.set_text(st.lbl_test_opus_tip, tr.tip_test_opus);

        let cur_l2 = get_combo(st.cmb_test_l2);
        let cur_r2 = get_combo(st.cmb_test_r2);
        let preset_labels: Vec<&str> = (0..8)
            .map(|i| trigger_preset_label(lang, TriggerPreset::from_index(i)))
            .collect();
        set_combo_items(st.cmb_test_l2, &preset_labels, cur_l2);
        set_combo_items(st.cmb_test_r2, &preset_labels, cur_r2);

        refresh_live_status(hwnd, st);
        set_pad_canvas_dpi(st.pad_canvas, st.dpi);
        update_pad_canvas(st.pad_canvas, st.mgr.live_input(), st.mgr.is_bt_connected(), st.lang);
        InvalidateRect(hwnd, null(), 1);
    }

    unsafe fn populate_settings_combos(st: &mut UiState, s: &BridgeSettings) {
        let tr = strings(st.lang);
        set_combo_items(
            st.cmb_lang,
            &["English", "Русский"],
            if st.lang == Lang::Ru { 1 } else { 0 },
        );
        let idle_idx = match s.idle_power_off_minutes {
            10 => 1,
            15 => 2,
            30 => 3,
            60 => 4,
            _ => 0,
        };
        set_combo_items(st.cmb_idle_off, &tr.idle_opts, idle_idx);
        set_combo_items(
            st.cmb_trig_cap,
            &tr.trig_cap_opts,
            (s.trigger_power_cap as usize).min(4),
        );
        let lb_idx = match s.lightbar_mode {
            LightbarMode::GameNative => 0,
            LightbarMode::BatteryGradient => 1,
            LightbarMode::StaticRgb(0, 0, 255) | LightbarMode::StaticRgb(0, 140, 255) => 2,
            LightbarMode::StaticRgb(255, 165, 0) => 3,
            LightbarMode::StaticRgb(_, _, _) => 4,
        };
        set_combo_items(st.cmb_lightbar, &tr.lightbar_opts, lb_idx);
        let idle_lb_idx = match s.idle_lightbar_mode {
            IdleLightbarMode::StaticRgb(0, 0, 255) | IdleLightbarMode::StaticRgb(0, 110, 255) => 0,
            IdleLightbarMode::BatteryCharge => 1,
            IdleLightbarMode::StaticRgb(255, 165, 0) => 2,
            IdleLightbarMode::StaticRgb(20, 220, 120) => 3,
            IdleLightbarMode::StaticRgb(_, _, _) => 4,
        };
        set_combo_items(st.cmb_idle_lightbar, &tr.idle_lightbar_opts, idle_lb_idx);
        st.set_enabled(
            st.cmb_idle_lightbar,
            s.lightbar_mode == LightbarMode::GameNative,
        );
        set_combo_items(
            st.cmb_led_bright,
            &tr.led_bright_opts,
            (s.led_brightness as usize).min(2),
        );
        let buf_idx = match s.bt_buffer_length {
            0..=33 => 0,
            34..=40 => 1,
            41..=54 => 2,
            55..=70 => 3,
            _ => 4,
        };
        set_combo_items(st.cmb_bt_buf, &tr.bt_buf_opts, buf_idx);
        let lat_idx = match s.max_haptic_latency_ms {
            0..=38 => 0,
            39..=54 => 1,
            55..=72 => 2,
            73..=100 => 3,
            _ => 4,
        };
        set_combo_items(st.cmb_max_lat, &tr.max_lat_opts, lat_idx);
    }

    unsafe fn build_controls(hwnd: Hwnd, h_inst: Hinstance, st: &mut UiState) {
        let tr = strings(st.lang);

        // --- Shared Top Header Bar (`y = 0..44`) ---
        let title_str = format!("DualSense Bridge v{APP_VERSION}");
        st.lbl_app_title = create_ctrl(
            st,
            hwnd,
            h_inst,
            "STATIC",
            &title_str,
            SS_LEFT,
            16,
            10,
            300,
            24,
            0,
            FontKind::Title,
        );
        st.btn_tab_main = create_ctrl(
            st,
            hwnd,
            h_inst,
            "BUTTON",
            tr.tab_main,
            BS_PUSHBUTTON | WS_TABSTOP,
            344,
            8,
            96,
            28,
            ID_TAB_MAIN,
            FontKind::Bold,
        );
        st.btn_tab_settings = create_ctrl(
            st,
            hwnd,
            h_inst,
            "BUTTON",
            tr.tab_settings,
            BS_PUSHBUTTON | WS_TABSTOP,
            446,
            8,
            96,
            28,
            ID_TAB_SETTINGS,
            FontKind::Bold,
        );
        st.btn_tab_test = create_ctrl(
            st,
            hwnd,
            h_inst,
            "BUTTON",
            tr.tab_test,
            BS_PUSHBUTTON | WS_TABSTOP,
            548,
            8,
            96,
            28,
            ID_TAB_TEST,
            FontKind::Bold,
        );
        for b in [st.btn_tab_main, st.btn_tab_settings, st.btn_tab_test] {
            apply_dark_theme(b, "DarkMode_Explorer");
        }

        // =========================================================================
        // TAB 0: MAIN (OVERVIEW + BLUETOOTH CHECKER) — `y = 52..516`
        // =========================================================================

        // Card 1: Connection & Controller (`x=16..644, y=52..158`)
        st.hdr_conn = create_ctrl(st, hwnd, h_inst, "STATIC", tr.card_connection, SS_LEFT, 28, 60, 290, 17, 0, FontKind::Section);
        st.lbl_conn_badge = create_ctrl(st, hwnd, h_inst, "STATIC", tr.status_waiting_pad, SS_RIGHT, 330, 60, 302, 17, 0, FontKind::Bold);
        st.lbl_pad_model = create_ctrl(st, hwnd, h_inst, "STATIC", "—", SS_LEFT, 28, 82, 360, 18, 0, FontKind::Ui);
        st.lbl_audio_jack = create_ctrl(st, hwnd, h_inst, "STATIC", tr.jack_speaker, SS_RIGHT, 396, 82, 236, 18, 0, FontKind::Small);
        st.lbl_vusb_state = create_ctrl(st, hwnd, h_inst, "STATIC", tr.vusb_waiting, SS_LEFT, 28, 104, 340, 18, 0, FontKind::Small);
        st.lbl_stream_state = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_RIGHT, 376, 104, 256, 18, 0, FontKind::Small);
        st.lbl_hidhide_state = create_ctrl(st, hwnd, h_inst, "STATIC", tr.hidhide_waiting, SS_LEFT, 28, 129, 396, 18, 0, FontKind::Small);
        st.btn_cloak = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_cloak_bt, BS_PUSHBUTTON | WS_TABSTOP, 434, 125, 96, 25, ID_BTN_CLOAK, FontKind::Small);
        st.btn_uncloak = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_uncloak, BS_PUSHBUTTON | WS_TABSTOP, 536, 125, 96, 25, ID_BTN_UNCLOAK, FontKind::Small);

        // Card Row 2 Left: Drivers & Runtime (`x=16..324, y=168..258`)
        st.hdr_drivers = create_ctrl(st, hwnd, h_inst, "STATIC", tr.card_drivers, SS_LEFT, 28, 176, 174, 17, 0, FontKind::Section);
        st.btn_install_deps = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_install_drivers, BS_PUSHBUTTON | WS_TABSTOP, 208, 173, 106, 23, ID_BTN_INSTALL_DEPS, FontKind::Small);
        st.lbl_drivers_row = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 28, 200, 286, 17, 0, FontKind::Small);
        st.lbl_opus_row = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 28, 219, 286, 17, 0, FontKind::Small);
        st.lbl_steam_tip = create_ctrl(st, hwnd, h_inst, "STATIC", tr.tip_steam_input, SS_LEFT, 28, 236, 286, 26, 0, FontKind::Small);

        // Card Row 2 Right: Live Latency & Link (`x=336..644, y=168..258`)
        st.hdr_metrics = create_ctrl(st, hwnd, h_inst, "STATIC", tr.card_metrics, SS_LEFT, 348, 176, 284, 17, 0, FontKind::Section);
        st.lbl_poll_row = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 348, 200, 284, 17, 0, FontKind::Small);
        st.lbl_tx_row = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 348, 219, 284, 17, 0, FontKind::Small);
        st.lbl_pkts_row = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 348, 238, 284, 16, 0, FontKind::Small);

        // Card 3: Bluetooth Adapter & Link Health Checker (`x=16..644, y=268..452`)
        st.hdr_bt = create_ctrl(st, hwnd, h_inst, "STATIC", tr.card_bt_checker, SS_LEFT, 28, 276, 360, 17, 0, FontKind::Section);
        st.lbl_bt_grade = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_RIGHT, 410, 276, 222, 17, 0, FontKind::Bold);
        st.lbl_bt_adapter = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 28, 299, 604, 18, 0, FontKind::Ui);
        st.lbl_bt_stats = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 28, 320, 604, 17, 0, FontKind::Small);
        st.lbl_bt_advice = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 28, 342, 604, 58, 0, FontKind::Small);
        st.btn_optimize_bt = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_optimize_weak_bt, BS_PUSHBUTTON | WS_TABSTOP, 28, 410, 178, 28, ID_BTN_OPTIMIZE_BT, FontKind::Bold);
        st.btn_recheck_bt = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_recheck_bt, BS_PUSHBUTTON | WS_TABSTOP, 214, 410, 126, 28, ID_BTN_RECHECK_BT, FontKind::Small);
        st.btn_power_off = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_power_off, BS_PUSHBUTTON | WS_TABSTOP, 502, 410, 130, 28, ID_BTN_POWER_OFF, FontKind::Small);

        // Quick Actions Row (`y=466..498`) — 4 balanced actions
        st.btn_check_update = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_check_updates, BS_PUSHBUTTON | WS_TABSTOP, 16, 466, 150, 32, ID_BTN_CHECK_UPDATE, FontKind::Bold);
        st.btn_config_audio = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_config_audio, BS_PUSHBUTTON | WS_TABSTOP, 174, 466, 156, 32, ID_BTN_CONFIG_AUDIO, FontKind::Bold);
        st.btn_reattach = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_reconnect, BS_PUSHBUTTON | WS_TABSTOP, 338, 466, 150, 32, ID_BTN_REATTACH, FontKind::Bold);
        st.btn_tray = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_minimize_tray, BS_PUSHBUTTON | WS_TABSTOP, 496, 466, 148, 32, ID_BTN_TRAY, FontKind::Bold);

        for b in [
            st.btn_cloak,
            st.btn_uncloak,
            st.btn_install_deps,
            st.btn_optimize_bt,
            st.btn_recheck_bt,
            st.btn_power_off,
            st.btn_check_update,
            st.btn_config_audio,
            st.btn_reattach,
            st.btn_tray,
        ] {
            apply_dark_theme(b, "DarkMode_Explorer");
        }

        st.main_ctrls.extend_from_slice(&[
            st.hdr_conn,
            st.lbl_conn_badge,
            st.lbl_pad_model,
            st.lbl_audio_jack,
            st.lbl_vusb_state,
            st.lbl_stream_state,
            st.lbl_hidhide_state,
            st.btn_cloak,
            st.btn_uncloak,
            st.hdr_drivers,
            st.btn_install_deps,
            st.lbl_drivers_row,
            st.lbl_opus_row,
            st.lbl_steam_tip,
            st.hdr_metrics,
            st.lbl_poll_row,
            st.lbl_tx_row,
            st.lbl_pkts_row,
            st.hdr_bt,
            st.lbl_bt_grade,
            st.lbl_bt_adapter,
            st.lbl_bt_stats,
            st.lbl_bt_advice,
            st.btn_optimize_bt,
            st.btn_recheck_bt,
            st.btn_power_off,
            st.btn_check_update,
            st.btn_config_audio,
            st.btn_reattach,
            st.btn_tray,
        ]);

        // =========================================================================
        // TAB 1: SETTINGS (GROUPED 2x2 CARDS + EN/RU) — `y = 52..516`
        // =========================================================================

        // Card L1: Bridge & System (`x=16..324, y=52..298`)
        st.hdr_grp_system = create_ctrl(st, hwnd, h_inst, "STATIC", tr.grp_system, SS_LEFT, 28, 60, 284, 17, 0, FontKind::Section);
        st.lbl_lang = create_ctrl(st, hwnd, h_inst, "STATIC", tr.lbl_language, SS_LEFT, 28, 84, 128, 18, 0, FontKind::Small);
        st.cmb_lang = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 160, 80, 152, 120, ID_CMB_LANG, FontKind::Ui);
        st.chk_enabled = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_bridge_enabled, BS_AUTOCHECKBOX | WS_TABSTOP, 28, 108, 284, 20, ID_CHK_ENABLED, FontKind::Small);
        st.chk_auto_attach = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_auto_attach, BS_AUTOCHECKBOX | WS_TABSTOP, 28, 131, 284, 20, ID_CHK_AUTO_ATTACH, FontKind::Small);
        st.chk_synth_mac = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_synthetic_mac, BS_AUTOCHECKBOX | WS_TABSTOP, 28, 154, 284, 20, ID_CHK_SYNTH_MAC, FontKind::Small);
        st.chk_hidhide = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_hidhide_auto, BS_AUTOCHECKBOX | WS_TABSTOP, 28, 177, 284, 20, ID_CHK_HIDHIDE, FontKind::Small);
        st.chk_keepalive = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_keepalive, BS_AUTOCHECKBOX | WS_TABSTOP, 28, 200, 284, 20, ID_CHK_KEEPALIVE, FontKind::Small);
        st.chk_startup = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_start_windows, BS_AUTOCHECKBOX | WS_TABSTOP, 28, 223, 284, 20, ID_CHK_STARTUP, FontKind::Small);
        st.chk_min_tray = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_min_tray, BS_AUTOCHECKBOX | WS_TABSTOP, 28, 246, 284, 20, ID_CHK_MIN_TRAY, FontKind::Small);
        st.chk_auto_updates = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_auto_updates, BS_AUTOCHECKBOX | WS_TABSTOP, 28, 269, 284, 20, ID_CHK_AUTO_UPDATES, FontKind::Small);

        // Card L2: Triggers, Power & Lightbar (`x=16..324, y=308..514`)
        st.hdr_grp_triggers = create_ctrl(st, hwnd, h_inst, "STATIC", tr.grp_triggers_led, SS_LEFT, 28, 316, 284, 17, 0, FontKind::Section);
        st.lbl_idle_off = create_ctrl(st, hwnd, h_inst, "STATIC", tr.lbl_idle_off, SS_LEFT, 28, 338, 284, 16, 0, FontKind::Small);
        st.cmb_idle_off = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 28, 354, 284, 160, ID_CMB_IDLE_OFF, FontKind::Small);
        st.lbl_trig_cap = create_ctrl(st, hwnd, h_inst, "STATIC", tr.lbl_trigger_cap, SS_LEFT, 28, 381, 284, 16, 0, FontKind::Small);
        st.cmb_trig_cap = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 28, 397, 284, 160, ID_CMB_TRIG_CAP, FontKind::Small);
        st.lbl_lightbar = create_ctrl(st, hwnd, h_inst, "STATIC", tr.lbl_lightbar, SS_LEFT, 28, 424, 284, 16, 0, FontKind::Small);
        st.cmb_lightbar = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 28, 440, 284, 160, ID_CMB_LIGHTBAR, FontKind::Small);
        st.lbl_idle_lightbar = create_ctrl(st, hwnd, h_inst, "STATIC", tr.lbl_idle_lightbar, SS_LEFT, 28, 467, 182, 16, 0, FontKind::Small);
        st.cmb_idle_lightbar = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 28, 483, 182, 160, ID_CMB_IDLE_LIGHTBAR, FontKind::Small);
        st.lbl_led_bright = create_ctrl(st, hwnd, h_inst, "STATIC", tr.lbl_led_bright, SS_LEFT, 218, 467, 94, 16, 0, FontKind::Small);
        st.cmb_led_bright = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 218, 483, 94, 120, ID_CMB_LED_BRIGHT, FontKind::Small);

        // Card R1: Audio & HD Haptics (`x=336..644, y=52..308`)
        st.hdr_grp_audio = create_ctrl(st, hwnd, h_inst, "STATIC", tr.grp_audio_haptics, SS_LEFT, 348, 60, 284, 17, 0, FontKind::Section);
        st.chk_speaker = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_speaker, BS_AUTOCHECKBOX | WS_TABSTOP, 348, 84, 284, 20, ID_CHK_SPEAKER, FontKind::Small);
        st.chk_mute_silent = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_mute_silent, BS_AUTOCHECKBOX | WS_TABSTOP, 348, 107, 284, 20, ID_CHK_MUTE_SILENT, FontKind::Small);
        st.chk_mic_duplex = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_mic_duplex, BS_AUTOCHECKBOX | WS_TABSTOP, 348, 130, 284, 20, ID_CHK_MIC_DUPLEX, FontKind::Small);
        st.chk_double_0x39 = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_double_0x39, BS_AUTOCHECKBOX | WS_TABSTOP, 348, 153, 284, 20, ID_CHK_DOUBLE_0X39, FontKind::Small);
        st.chk_footstep_boost = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_footstep_boost, BS_AUTOCHECKBOX | WS_TABSTOP, 348, 176, 284, 20, ID_CHK_FOOTSTEP_BOOST, FontKind::Small);
        st.lbl_gain = create_ctrl(st, hwnd, h_inst, "STATIC", "HD Haptics Gain: 100%", SS_LEFT, 348, 205, 284, 17, 0, FontKind::Bold);
        st.sld_haptics = create_ctrl(st, hwnd, h_inst, "msctls_trackbar32", "", TBS_HORZ | TBS_AUTOTICKS | WS_TABSTOP, 344, 224, 290, 28, ID_SLD_HAPTICS, FontKind::Small);
        SendMessageW(st.sld_haptics, TBM_SETRANGE, 1, (200 << 16) | 10);
        SendMessageW(st.sld_haptics, TBM_SETTICFREQ, 25, 0);
        st.lbl_quad_tip = create_ctrl(st, hwnd, h_inst, "STATIC", tr.tip_quadraphonic, SS_LEFT, 348, 258, 284, 40, 0, FontKind::Small);

        // Card R2: Latency & Bluetooth (`x=336..644, y=318..514`)
        st.hdr_grp_latency = create_ctrl(st, hwnd, h_inst, "STATIC", tr.grp_latency_bt, SS_LEFT, 348, 326, 284, 17, 0, FontKind::Section);
        st.chk_weak_bt = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.chk_weak_bt_mode, BS_AUTOCHECKBOX | WS_TABSTOP, 348, 350, 284, 20, ID_CHK_WEAK_BT, FontKind::Small);
        st.lbl_bt_buf = create_ctrl(st, hwnd, h_inst, "STATIC", tr.lbl_bt_buffer, SS_LEFT, 348, 377, 284, 16, 0, FontKind::Small);
        st.cmb_bt_buf = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 348, 394, 284, 160, ID_CMB_BT_BUF, FontKind::Small);
        st.lbl_max_lat = create_ctrl(st, hwnd, h_inst, "STATIC", tr.lbl_max_lat, SS_LEFT, 348, 424, 284, 16, 0, FontKind::Small);
        st.cmb_max_lat = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 348, 441, 284, 160, ID_CMB_MAX_LAT, FontKind::Small);
        st.btn_reset = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_reset_defaults, BS_PUSHBUTTON | WS_TABSTOP, 348, 476, 136, 28, ID_BTN_RESET, FontKind::Small);
        st.btn_low_lat = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_low_lat_preset, BS_PUSHBUTTON | WS_TABSTOP, 496, 476, 136, 28, ID_BTN_LOW_LAT, FontKind::Small);

        for c in [
            st.cmb_lang,
            st.cmb_idle_off,
            st.cmb_trig_cap,
            st.cmb_lightbar,
            st.cmb_idle_lightbar,
            st.cmb_led_bright,
            st.cmb_bt_buf,
            st.cmb_max_lat,
        ] {
            apply_dark_theme(c, "DarkMode_CFD");
        }
        for c in [
            st.chk_enabled,
            st.chk_auto_attach,
            st.chk_synth_mac,
            st.chk_hidhide,
            st.chk_keepalive,
            st.chk_startup,
            st.chk_min_tray,
            st.chk_auto_updates,
            st.chk_speaker,
            st.chk_mute_silent,
            st.chk_mic_duplex,
            st.chk_double_0x39,
            st.chk_footstep_boost,
            st.chk_weak_bt,
            st.btn_reset,
            st.btn_low_lat,
        ] {
            apply_dark_theme(c, "DarkMode_Explorer");
        }

        st.settings_ctrls.extend_from_slice(&[
            st.hdr_grp_system,
            st.lbl_lang,
            st.cmb_lang,
            st.chk_enabled,
            st.chk_auto_attach,
            st.chk_synth_mac,
            st.chk_hidhide,
            st.chk_keepalive,
            st.chk_startup,
            st.chk_min_tray,
            st.chk_auto_updates,
            st.hdr_grp_triggers,
            st.lbl_idle_off,
            st.cmb_idle_off,
            st.lbl_trig_cap,
            st.cmb_trig_cap,
            st.lbl_lightbar,
            st.cmb_lightbar,
            st.lbl_idle_lightbar,
            st.cmb_idle_lightbar,
            st.lbl_led_bright,
            st.cmb_led_bright,
            st.hdr_grp_audio,
            st.chk_speaker,
            st.chk_mute_silent,
            st.chk_mic_duplex,
            st.chk_double_0x39,
            st.chk_footstep_boost,
            st.lbl_gain,
            st.sld_haptics,
            st.lbl_quad_tip,
            st.hdr_grp_latency,
            st.chk_weak_bt,
            st.lbl_bt_buf,
            st.cmb_bt_buf,
            st.lbl_max_lat,
            st.cmb_max_lat,
            st.btn_reset,
            st.btn_low_lat,
        ]);

        // =========================================================================
        // TAB 2: TEST (GDI+ VECTOR CANVAS + TRIGGERS + SOUND/HAPTICS) — `y = 52..516`
        // =========================================================================
        st.pad_canvas = create_pad_canvas(
            hwnd,
            h_inst,
            scale_px(16, st.dpi),
            scale_px(52, st.dpi),
            scale_px(628, st.dpi),
            scale_px(284, st.dpi),
            st.dpi,
            st.lang,
        );
        st.layout_items.push(LayoutItem {
            hwnd: st.pad_canvas,
            x: 16,
            y: 52,
            w: 628,
            h: 284,
            font: FontKind::Ui,
        });

        // Card T1: Adaptive Triggers Test (`x=16..644, y=346..420`)
        st.hdr_test_trig = create_ctrl(st, hwnd, h_inst, "STATIC", tr.grp_test_triggers, SS_LEFT, 28, 354, 400, 17, 0, FontKind::Section);
        st.lbl_test_l2 = create_ctrl(st, hwnd, h_inst, "STATIC", "L2:", SS_LEFT, 28, 381, 24, 18, 0, FontKind::Bold);
        st.cmb_test_l2 = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 54, 377, 162, 200, ID_TEST_CMB_L2, FontKind::Small);
        st.lbl_test_r2 = create_ctrl(st, hwnd, h_inst, "STATIC", "R2:", SS_LEFT, 224, 381, 24, 18, 0, FontKind::Bold);
        st.cmb_test_r2 = create_ctrl(st, hwnd, h_inst, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 250, 377, 162, 200, ID_TEST_CMB_R2, FontKind::Small);
        st.btn_test_apply_trig = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_apply_triggers, BS_PUSHBUTTON | WS_TABSTOP, 422, 376, 114, 27, ID_TEST_BTN_APPLY_TRIG, FontKind::Bold);
        st.btn_test_clear_trig = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_release_triggers, BS_PUSHBUTTON | WS_TABSTOP, 542, 376, 90, 27, ID_TEST_BTN_CLEAR_TRIG, FontKind::Small);

        let preset_labels: Vec<&str> = (0..8)
            .map(|i| trigger_preset_label(st.lang, TriggerPreset::from_index(i)))
            .collect();
        set_combo_items(st.cmb_test_l2, &preset_labels, 4); // Bow Tension Snap
        set_combo_items(st.cmb_test_r2, &preset_labels, 3); // Weapon Break

        // Card T2: Sound, Lightbar & HD Haptics Test (`x=16..644, y=430..514`)
        st.hdr_test_sound = create_ctrl(st, hwnd, h_inst, "STATIC", tr.grp_test_sound, SS_LEFT, 28, 438, 448, 17, 0, FontKind::Section);
        st.btn_test_lightbar = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_test_lightbar, BS_PUSHBUTTON | WS_TABSTOP, 487, 434, 145, 23, ID_TEST_BTN_LIGHTBAR, FontKind::Small);
        st.btn_test_chime = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_test_chime, BS_PUSHBUTTON | WS_TABSTOP, 28, 461, 145, 28, ID_TEST_BTN_CHIME, FontKind::Small);
        st.btn_test_haptics = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_test_haptics, BS_PUSHBUTTON | WS_TABSTOP, 181, 461, 145, 28, ID_TEST_BTN_HAPTICS, FontKind::Small);
        st.btn_test_footsteps = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_test_footsteps, BS_PUSHBUTTON | WS_TABSTOP, 334, 461, 145, 28, ID_TEST_BTN_FOOTSTEPS, FontKind::Small);
        st.btn_test_rumble = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_test_rumble, BS_PUSHBUTTON | WS_TABSTOP, 487, 461, 145, 28, ID_TEST_BTN_RUMBLE, FontKind::Small);
        st.lbl_test_opus_tip = create_ctrl(st, hwnd, h_inst, "STATIC", tr.tip_test_opus, SS_LEFT, 28, 493, 604, 16, 0, FontKind::Small);

        for c in [st.cmb_test_l2, st.cmb_test_r2] {
            apply_dark_theme(c, "DarkMode_CFD");
        }
        for b in [
            st.btn_test_apply_trig,
            st.btn_test_clear_trig,
            st.btn_test_lightbar,
            st.btn_test_chime,
            st.btn_test_haptics,
            st.btn_test_footsteps,
            st.btn_test_rumble,
        ] {
            apply_dark_theme(b, "DarkMode_Explorer");
        }

        st.test_ctrls.extend_from_slice(&[
            st.pad_canvas,
            st.hdr_test_trig,
            st.lbl_test_l2,
            st.cmb_test_l2,
            st.lbl_test_r2,
            st.cmb_test_r2,
            st.btn_test_apply_trig,
            st.btn_test_clear_trig,
            st.hdr_test_sound,
            st.btn_test_lightbar,
            st.btn_test_chime,
            st.btn_test_haptics,
            st.btn_test_footsteps,
            st.btn_test_rumble,
            st.lbl_test_opus_tip,
        ]);

        // --- Shared Footer Strip (`y = 524..568`) ---
        st.lbl_footer_status = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 16, 535, 548, 18, 0, FontKind::Small);
        st.lbl_update_status = create_ctrl(st, hwnd, h_inst, "STATIC", "", SS_LEFT, 16, 535, 296, 18, 0, FontKind::Small);
        st.pb_update = create_ctrl(st, hwnd, h_inst, "msctls_progress32", "", PBS_SMOOTH, 320, 534, 242, 18, 0, FontKind::Small);
        let empty_w = wide("");
        let _ = SetWindowTheme(st.pb_update, empty_w.as_ptr(), empty_w.as_ptr());
        SendMessageW(st.pb_update, PBM_SETBKCOLOR, 0, RGB_CTRL_BG as isize);
        SendMessageW(st.pb_update, PBM_SETBARCOLOR, 0, RGB_ACCENT as isize);
        SendMessageW(st.pb_update, PBM_SETRANGE32, 0, 100);
        ShowWindow(st.lbl_update_status, SW_HIDE);
        ShowWindow(st.pb_update, SW_HIDE);
        st.btn_quit = create_ctrl(st, hwnd, h_inst, "BUTTON", tr.btn_quit, BS_PUSHBUTTON | WS_TABSTOP, 572, 530, 72, 26, ID_BTN_QUIT, FontKind::Small);
        apply_dark_theme(st.btn_quit, "DarkMode_Explorer");

        // Tag control roles for crisp Dark-Mode painting in WM_CTLCOLORSTATIC/BTN
        st.section_labels.extend_from_slice(&[
            st.hdr_conn,
            st.hdr_drivers,
            st.hdr_metrics,
            st.hdr_bt,
            st.hdr_grp_system,
            st.hdr_grp_triggers,
            st.hdr_grp_audio,
            st.hdr_grp_latency,
            st.hdr_test_trig,
            st.hdr_test_sound,
        ]);
        st.muted_labels.extend_from_slice(&[
            st.lbl_audio_jack,
            st.lbl_vusb_state,
            st.lbl_stream_state,
            st.lbl_steam_tip,
            st.lbl_pkts_row,
            st.lbl_bt_stats,
            st.lbl_quad_tip,
            st.lbl_test_opus_tip,
            st.lbl_footer_status,
        ]);
        st.card_static_ctrls.extend_from_slice(&[
            st.hdr_conn,
            st.lbl_conn_badge,
            st.lbl_pad_model,
            st.lbl_audio_jack,
            st.lbl_vusb_state,
            st.lbl_stream_state,
            st.lbl_hidhide_state,
            st.hdr_drivers,
            st.lbl_drivers_row,
            st.lbl_opus_row,
            st.lbl_steam_tip,
            st.hdr_metrics,
            st.lbl_poll_row,
            st.lbl_tx_row,
            st.lbl_pkts_row,
            st.hdr_bt,
            st.lbl_bt_grade,
            st.lbl_bt_adapter,
            st.lbl_bt_stats,
            st.lbl_bt_advice,
            st.hdr_grp_system,
            st.lbl_lang,
            st.hdr_grp_triggers,
            st.lbl_idle_off,
            st.lbl_trig_cap,
            st.lbl_lightbar,
            st.lbl_idle_lightbar,
            st.lbl_led_bright,
            st.hdr_grp_audio,
            st.lbl_gain,
            st.lbl_quad_tip,
            st.hdr_grp_latency,
            st.lbl_bt_buf,
            st.lbl_max_lat,
            st.hdr_test_trig,
            st.lbl_test_l2,
            st.lbl_test_r2,
            st.hdr_test_sound,
            st.lbl_test_opus_tip,
        ]);
        st.card_bg_ctrls.extend_from_slice(&[
            st.chk_enabled,
            st.chk_auto_attach,
            st.chk_synth_mac,
            st.chk_hidhide,
            st.chk_keepalive,
            st.chk_startup,
            st.chk_min_tray,
            st.chk_auto_updates,
            st.chk_speaker,
            st.chk_mute_silent,
            st.chk_mic_duplex,
            st.chk_double_0x39,
            st.chk_footstep_boost,
            st.sld_haptics,
            st.chk_weak_bt,
        ]);

        load_settings_into_controls(st);
        set_active_tab(hwnd, st, 0);
    }

    unsafe fn set_active_tab(hwnd: Hwnd, st: &mut UiState, tab: u8) {
        st.active_tab = tab;
        for &c in &st.main_ctrls {
            ShowWindow(c, if tab == 0 { SW_SHOWNORMAL } else { SW_HIDE });
        }
        for &c in &st.settings_ctrls {
            ShowWindow(c, if tab == 1 { SW_SHOWNORMAL } else { SW_HIDE });
        }
        for &c in &st.test_ctrls {
            ShowWindow(c, if tab == 2 { SW_SHOWNORMAL } else { SW_HIDE });
        }

        if tab == 2 && IsWindowVisible(hwnd) != 0 {
            SetTimer(hwnd, TIMER_CANVAS_ID, 33, null());
            update_pad_canvas(
                st.pad_canvas,
                st.mgr.live_input(),
                st.mgr.is_bt_connected(),
                st.lang,
            );
        } else {
            KillTimer(hwnd, TIMER_CANVAS_ID);
        }
        InvalidateRect(hwnd, null(), 1);
    }

    unsafe fn load_settings_into_controls(st: &mut UiState) {
        let s = st.mgr.settings();
        st.lang = Lang::from_code(&s.language);
        set_check(st.chk_enabled, s.bridge_enabled);
        set_check(st.chk_auto_attach, s.auto_attach_usbip);
        set_check(st.chk_synth_mac, s.synthetic_mac);
        set_check(st.chk_hidhide, s.hidhide_cloak_bt);
        set_check(st.chk_keepalive, s.keepalive_enabled);
        set_check(st.chk_startup, s.start_with_windows);
        set_check(st.chk_min_tray, s.minimize_to_tray);
        set_check(st.chk_auto_updates, s.auto_check_updates);
        set_check(st.chk_speaker, s.speaker_enabled);
        set_check(st.chk_mute_silent, s.mute_amp_when_silent);
        set_check(st.chk_mic_duplex, s.mic_duplex_enabled);
        set_check(st.chk_double_0x39, s.double_frame_0x39);
        set_check(st.chk_footstep_boost, s.footstep_boost);
        set_check(st.chk_weak_bt, s.weak_bt_mode);

        let pct = (s.haptics_gain * 100.0).round().clamp(10.0, 200.0) as i32;
        SendMessageW(st.sld_haptics, TBM_SETPOS, 1, pct as isize);
        let gain_lbl = format!("{}: {}%", strings(st.lang).lbl_haptics_gain, pct);
        st.set_text(st.lbl_gain, &gain_lbl);

        populate_settings_combos(st, &s);
    }

    unsafe fn sync_controls_to_settings(hwnd: Hwnd, st: &mut UiState, save_now: bool) {
        let prev = st.mgr.settings();
        let mut s = prev.clone();

        let new_lang = if get_combo(st.cmb_lang) == 1 {
            Lang::Ru
        } else {
            Lang::En
        };
        let lang_changed = new_lang != st.lang;
        s.language = new_lang.code().to_string();

        s.bridge_enabled = get_check(st.chk_enabled);
        s.auto_attach_usbip = get_check(st.chk_auto_attach);
        s.synthetic_mac = get_check(st.chk_synth_mac);
        s.hidhide_cloak_bt = get_check(st.chk_hidhide);
        s.keepalive_enabled = get_check(st.chk_keepalive);
        s.start_with_windows = get_check(st.chk_startup);
        s.minimize_to_tray = get_check(st.chk_min_tray);
        s.auto_check_updates = get_check(st.chk_auto_updates);
        s.speaker_enabled = get_check(st.chk_speaker);
        s.mute_amp_when_silent = get_check(st.chk_mute_silent);
        s.mic_duplex_enabled = get_check(st.chk_mic_duplex);
        s.double_frame_0x39 = get_check(st.chk_double_0x39);
        s.footstep_boost = get_check(st.chk_footstep_boost);
        s.weak_bt_mode = get_check(st.chk_weak_bt);

        let pct = (SendMessageW(st.sld_haptics, TBM_GETPOS, 0, 0) as i32).clamp(10, 200);
        s.haptics_gain = (pct as f32) / 100.0;
        let gain_lbl = format!("{}: {}%", strings(new_lang).lbl_haptics_gain, pct);
        st.set_text(st.lbl_gain, &gain_lbl);

        s.idle_power_off_minutes = match get_combo(st.cmb_idle_off) {
            1 => 10,
            2 => 15,
            3 => 30,
            4 => 60,
            _ => 0,
        };
        let cap_idx = get_combo(st.cmb_trig_cap) as u8;
        if !(cap_idx == 4 && prev.trigger_power_cap > 4) {
            s.trigger_power_cap = cap_idx.min(4);
        }
        s.lightbar_mode = match get_combo(st.cmb_lightbar) {
            1 => LightbarMode::BatteryGradient,
            2 => LightbarMode::StaticRgb(0, 0, 255),
            3 => LightbarMode::StaticRgb(255, 165, 0),
            4 => match prev.lightbar_mode {
                LightbarMode::StaticRgb(r, g, b)
                    if (r, g, b) != (0, 0, 255)
                        && (r, g, b) != (0, 140, 255)
                        && (r, g, b) != (255, 165, 0) =>
                {
                    LightbarMode::StaticRgb(r, g, b)
                }
                _ => LightbarMode::StaticRgb(235, 240, 255),
            },
            _ => LightbarMode::GameNative,
        };
        s.idle_lightbar_mode = match get_combo(st.cmb_idle_lightbar) {
            1 => IdleLightbarMode::BatteryCharge,
            2 => IdleLightbarMode::StaticRgb(255, 165, 0),
            3 => IdleLightbarMode::StaticRgb(20, 220, 120),
            4 => match prev.idle_lightbar_mode {
                IdleLightbarMode::StaticRgb(r, g, b)
                    if (r, g, b) != (0, 0, 255)
                        && (r, g, b) != (0, 110, 255)
                        && (r, g, b) != (255, 165, 0)
                        && (r, g, b) != (20, 220, 120) =>
                {
                    IdleLightbarMode::StaticRgb(r, g, b)
                }
                _ => IdleLightbarMode::StaticRgb(220, 230, 255),
            },
            _ => IdleLightbarMode::StaticRgb(0, 0, 255),
        };
        st.set_enabled(
            st.cmb_idle_lightbar,
            s.lightbar_mode == LightbarMode::GameNative,
        );
        s.led_brightness = (get_combo(st.cmb_led_bright) as u8).min(2);
        s.bt_buffer_length = match get_combo(st.cmb_bt_buf) {
            0 => 32,
            1 => 36,
            2 => 48,
            3 => 64,
            _ => 80,
        };
        s.max_haptic_latency_ms = match get_combo(st.cmb_max_lat) {
            0 => 30,
            1 => 48,
            2 => 60,
            3 => 85,
            _ => 120,
        };

        if s.start_with_windows != prev.start_with_windows {
            if let Err(e) = set_start_with_windows(s.start_with_windows) {
                st.mgr.push_log(format!("Startup registry: {e}"));
                s.start_with_windows = prev.start_with_windows;
                set_check(st.chk_startup, s.start_with_windows);
            }
        }

        if save_now {
            st.mgr.update_settings(s);
        }
        if lang_changed {
            st.lang = new_lang;
            apply_language(hwnd, st);
        }
    }

    unsafe fn refresh_live_status(hwnd: Hwnd, st: &mut UiState) {
        let snap = st.mgr.snapshot();
        let tr = strings(st.lang);
        let h = &snap.bt_health;

        // Card 1: Connection & Controller
        let (badge_txt, badge_col) = if snap.bt_connected {
            let bat = snap.battery_percent.unwrap_or(0);
            if snap.charging {
                (format!("{} • {}% ({})", tr.status_connected, bat, tr.status_charging), RGB_OK)
            } else {
                (format!("{} • {}%", tr.status_connected, bat), RGB_OK)
            }
        } else if snap.wired_usb_detected {
            (tr.status_wired_usb_detected.to_string(), RGB_WARN)
        } else {
            (tr.status_waiting_pad.to_string(), RGB_MUTED)
        };
        if st.conn_badge_color != badge_col {
            st.conn_badge_color = badge_col;
            InvalidateRect(st.lbl_conn_badge, null(), 1);
        }
        st.set_text(st.lbl_conn_badge, &badge_txt);

        let model_txt = if snap.bt_connected {
            format!("{}  ({})", snap.product_name, snap.bt_mac)
        } else {
            tr.status_waiting_pad.to_string()
        };
        st.set_text(st.lbl_pad_model, &model_txt);
        st.set_text(
            st.lbl_audio_jack,
            if snap.headphones_plugged {
                tr.jack_headphones
            } else {
                tr.jack_speaker
            },
        );
        st.set_text(
            st.lbl_vusb_state,
            if snap.virtual_usb_attached {
                tr.vusb_attached
            } else {
                tr.vusb_waiting
            },
        );
        let stream_txt = if snap.haptics_active {
            format!(
                "{}  |  {} ({}%)",
                if snap.audio_streaming { tr.stream_active } else { tr.stream_idle },
                tr.haptics_on,
                snap.haptics_peak_pct
            )
        } else {
            format!(
                "{}  |  {}",
                if snap.audio_streaming { tr.stream_active } else { tr.stream_idle },
                tr.haptics_idle
            )
        };
        st.set_text(st.lbl_stream_state, &stream_txt);

        let (hh_txt, hh_col) = if snap.deps.hidhide_cli.is_none() {
            (tr.hidhide_not_installed.to_string(), RGB_MUTED)
        } else if snap.hidhide_cloaked {
            (tr.hidhide_cloaked_ok.to_string(), RGB_OK)
        } else if snap.bt_connected {
            (tr.hidhide_not_cloaked.to_string(), RGB_WARN)
        } else {
            (tr.hidhide_waiting.to_string(), RGB_MUTED)
        };
        if st.hidhide_color != hh_col {
            st.hidhide_color = hh_col;
            InvalidateRect(st.lbl_hidhide_state, null(), 1);
        }
        st.set_text(st.lbl_hidhide_state, &hh_txt);
        let can_cloak = snap.bt_connected && snap.deps.hidhide_cli.is_some();
        let action_busy = st.action_in_progress;
        st.set_enabled(st.btn_cloak, !action_busy && can_cloak && !snap.hidhide_cloaked);
        st.set_enabled(st.btn_uncloak, !action_busy && can_cloak && snap.hidhide_cloaked);

        // Card 2 Left: Drivers & Runtime
        let usbip_s = if snap.deps.usbip_exe.is_some() { "OK" } else { tr.usbip_missing };
        let hh_s = if snap.deps.hidhide_cli.is_some() { "OK" } else { "—" };
        st.set_text(
            st.lbl_drivers_row,
            &format!("usbip-win2: {usbip_s}   |   HidHide: {hh_s}"),
        );
        st.set_text(
            st.lbl_opus_row,
            if snap.deps.opus_loaded {
                tr.opus_loaded
            } else {
                tr.opus_missing
            },
        );
        let needs_drivers = snap.deps.usbip_exe.is_none() || snap.deps.hidhide_cli.is_none();
        if st.driver_install_in_progress {
            st.set_enabled(st.btn_install_deps, false);
            st.set_text(st.btn_install_deps, tr.btn_installing);
        } else {
            st.set_enabled(st.btn_install_deps, needs_drivers);
            st.set_text(
                st.btn_install_deps,
                if needs_drivers {
                    tr.btn_install_drivers
                } else {
                    tr.btn_drivers_ok
                },
            );
        }

        // Card 2 Right: Live Latency & Link Metrics
        let poll_txt = if snap.bt_connected {
            if st.lang == Lang::Ru {
                format!(
                    "Опрос: {:.0} Гц   |   Джиттер: {:.1} мс",
                    h.input_hz, h.input_jitter_ms
                )
            } else {
                format!(
                    "Polling: {:.0} Hz   |   Jitter: {:.1} ms",
                    h.input_hz, h.input_jitter_ms
                )
            }
        } else if st.lang == Lang::Ru {
            "Опрос: — Гц   |   Джиттер: — мс".to_string()
        } else {
            "Polling: — Hz   |   Jitter: — ms".to_string()
        };
        st.set_text(st.lbl_poll_row, &poll_txt);

        let tx_txt = if st.lang == Lang::Ru {
            format!(
                "BT TX: {:.1} мс средн.  /  {:.1} мс пик",
                h.avg_write_ms, h.peak_write_ms
            )
        } else {
            format!(
                "BT TX: {:.1} ms avg  /  {:.1} ms peak",
                h.avg_write_ms, h.peak_write_ms
            )
        };
        st.set_text(st.lbl_tx_row, &tx_txt);
        let led_suffix = match snap.last_game_lightbar {
            Some((r, g, b)) => format!(" • LED:#{r:02X}{g:02X}{b:02X}"),
            None => String::new(),
        };
        st.set_text(
            st.lbl_pkts_row,
            &format!(
                "In {} • Out {} • Aud {} • L2:{:02X} R2:{:02X}{}",
                snap.input_reports,
                snap.output_reports,
                snap.bt_audio_packets,
                snap.last_game_l2_mode,
                snap.last_game_r2_mode,
                led_suffix
            ),
        );

        // Card 3: Bluetooth Adapter & Link Health Checker
        let weak_bt_active = st.mgr.settings().weak_bt_mode;
        let grade_txt = bt_grade_badge(st.lang, h.grade);
        let grade_col = match h.grade {
            BtHealthGrade::Optimal => RGB_OK,
            BtHealthGrade::Good => RGB_ACCENT,
            BtHealthGrade::Moderate => RGB_WARN,
            BtHealthGrade::Weak | BtHealthGrade::Unknown => RGB_ERR,
        };
        if st.bt_grade_color != grade_col {
            st.bt_grade_color = grade_col;
            InvalidateRect(st.lbl_bt_grade, null(), 1);
        }
        st.set_text(st.lbl_bt_grade, grade_txt);

        let adapter_txt = if h.radio.found {
            let mut line = format!("{}  •  {}", h.radio.name, h.radio.bt_spec_label());
            if h.radio.co_connected_audio > 0 {
                let tag = if st.lang == Lang::Ru {
                    format!("  •  +{} BT-аудио!", h.radio.co_connected_audio)
                } else {
                    format!("  •  +{} BT Audio!", h.radio.co_connected_audio)
                };
                line.push_str(&tag);
            }
            line
        } else if st.lang == Lang::Ru {
            "Активный Bluetooth-радиомодуль не обнаружен".to_string()
        } else {
            "No active Windows Bluetooth radio detected".to_string()
        };
        st.set_text(st.lbl_bt_adapter, &adapter_txt);

        let bt_stats_txt = if st.lang == Lang::Ru {
            format!(
                "Спайки >15мс (10с): {}  •  Затыки (30с): {}  •  Дропы: {}",
                h.write_spikes_10s, h.audio_stalls_30s, h.audio_drops
            )
        } else {
            format!(
                "Spikes >15ms (10s): {}  •  Stalls (30s): {}  •  Drops: {}",
                h.write_spikes_10s, h.audio_stalls_30s, h.audio_drops
            )
        };
        st.set_text(st.lbl_bt_stats, &bt_stats_txt);

        let advice = bt_diagnosis_tip(st.lang, h.issue, weak_bt_active);
        let advice_col = match h.grade {
            BtHealthGrade::Weak | BtHealthGrade::Unknown => RGB_WARN,
            BtHealthGrade::Moderate => RGB_TEXT,
            _ => RGB_MUTED,
        };
        if st.bt_advice_color != advice_col {
            st.bt_advice_color = advice_col;
            InvalidateRect(st.lbl_bt_advice, null(), 1);
        }
        st.set_text(st.lbl_bt_advice, advice);

        st.set_text(
            st.btn_optimize_bt,
            if weak_bt_active {
                tr.btn_restore_low_lat
            } else {
                tr.btn_optimize_weak_bt
            },
        );
        st.set_enabled(st.btn_power_off, !st.action_in_progress && snap.bt_connected);
        st.set_enabled(st.btn_recheck_bt, !st.action_in_progress);
        st.set_enabled(st.btn_reattach, !st.action_in_progress);
        st.set_enabled(st.btn_config_audio, !st.action_in_progress);

        // Footer & Tray tooltip
        if !st.update_in_progress {
            st.set_text(st.lbl_footer_status, &snap.last_status_message);
        }

        let tip = if snap.bt_connected {
            format!(
                "DualSense Bridge v{APP_VERSION} — {} ({}%)",
                snap.product_name,
                snap.battery_percent.unwrap_or(0)
            )
        } else {
            format!("DualSense Bridge v{APP_VERSION} — {}", tr.status_waiting_pad)
        };
        update_tray_tooltip(hwnd, st, &tip);
    }

    unsafe fn spawn_main_action(hwnd: Hwnd, st: &mut UiState, action: MainAction) {
        if st.action_in_progress {
            return;
        }
        st.action_in_progress = true;
        for b in [
            st.btn_cloak,
            st.btn_uncloak,
            st.btn_config_audio,
            st.btn_reattach,
            st.btn_recheck_bt,
            st.btn_power_off,
        ] {
            st.set_enabled(b, false);
        }
        let mgr = Arc::clone(&st.mgr);
        let alive = Arc::clone(&st.alive);
        let inbox = Arc::clone(&st.inbox);
        let dlg_audio_title = strings(st.lang).dlg_audio_title.to_string();
        let hwnd_raw = hwnd as usize;
        if std::thread::Builder::new()
            .name("ds-win-action".into())
            .spawn(move || {
                match action {
                    MainAction::Cloak => {
                        if mgr.apply_hidhide_cloak().is_err() {
                            let _ = mgr.cloak_bt_elevated();
                        }
                    }
                    MainAction::Uncloak => {
                        let _ = mgr.uncloak_hidhide();
                    }
                    MainAction::Reattach => {
                        let _ = mgr.reattach_usbip();
                    }
                    MainAction::RecheckBt => {
                        let _ = mgr.recheck_bluetooth_adapter();
                    }
                    MainAction::PowerOff => {
                        let _ = mgr.power_off_controller();
                    }
                    MainAction::ConfigureAudio => {
                        let res = mgr.configure_dualsense_audio(hwnd_raw);
                        if let Ok(mut b) = inbox.lock() {
                            b.action_modal = Some((dlg_audio_title, res));
                        }
                    }
                }
                if alive.load(Ordering::Acquire) {
                    PostMessageW(hwnd_raw as Hwnd, WM_APP_ACTION_DONE, 0, 0);
                }
            })
            .is_err()
        {
            st.action_in_progress = false;
            refresh_live_status(hwnd, st);
        }
    }

    unsafe fn spawn_driver_install(hwnd: Hwnd, st: &mut UiState) {
        if st.driver_install_in_progress {
            return;
        }
        let tr = strings(st.lang);
        st.driver_install_in_progress = true;
        st.set_enabled(st.btn_install_deps, false);
        st.set_text(st.btn_install_deps, tr.btn_installing);
        let mgr = Arc::clone(&st.mgr);
        let alive = Arc::clone(&st.alive);
        let inbox = Arc::clone(&st.inbox);
        let hwnd_raw = hwnd as usize;
        if std::thread::Builder::new()
            .name("ds-win-install-deps".into())
            .spawn(move || {
                let res = mgr.install_missing_drivers();
                if alive.load(Ordering::Acquire) {
                    if let Ok(mut b) = inbox.lock() {
                        b.driver_res = Some(res);
                    }
                    PostMessageW(hwnd_raw as Hwnd, WM_APP_DRIVER_DONE, 0, 0);
                }
            })
            .is_err()
        {
            st.driver_install_in_progress = false;
            refresh_live_status(hwnd, st);
        }
    }

    unsafe fn spawn_update_check(hwnd: Hwnd, st: &mut UiState, silent: bool) {
        if UPDATE_BUSY
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let tr = strings(st.lang);
        if !silent {
            st.set_enabled(st.btn_check_update, false);
            st.set_text(st.btn_check_update, tr.btn_checking_updates);
        }
        let mgr = Arc::clone(&st.mgr);
        let alive = Arc::clone(&st.alive);
        let inbox = Arc::clone(&st.inbox);
        let hwnd_raw = hwnd as usize;

        if std::thread::Builder::new()
            .name("ds-win-updater".into())
            .spawn(move || {
                if silent {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if !alive.load(Ordering::Acquire) {
                        UPDATE_BUSY.store(false, Ordering::SeqCst);
                        return;
                    }
                }
                let res = check_for_updates();
                if !alive.load(Ordering::Acquire) {
                    UPDATE_BUSY.store(false, Ordering::SeqCst);
                    return;
                }
                if let Ok(UpdateCheckOutcome::UpdateAvailable { ref release, .. }) = res {
                    mgr.push_log(format!(
                        "Update available: {} (current v{APP_VERSION})",
                        release.tag_name
                    ));
                }
                if let Ok(mut b) = inbox.lock() {
                    b.update_check = Some((silent, res));
                }
                PostMessageW(hwnd_raw as Hwnd, WM_APP_UPDATE_CHECK_DONE, 0, 0);
            })
            .is_err()
        {
            UPDATE_BUSY.store(false, Ordering::SeqCst);
            if !silent {
                st.set_enabled(st.btn_check_update, true);
                st.set_text(st.btn_check_update, tr.btn_check_updates);
            }
        }
    }

    unsafe fn start_update_download(hwnd: Hwnd, st: &mut UiState, release: ReleaseInfo) {
        let mgr = Arc::clone(&st.mgr);
        let alive = Arc::clone(&st.alive);
        let inbox = Arc::clone(&st.inbox);
        let hwnd_raw = hwnd as usize;
        let tr = strings(st.lang);

        st.update_in_progress = true;
        ShowWindow(st.lbl_footer_status, SW_HIDE);
        ShowWindow(st.lbl_update_status, SW_SHOWNORMAL);
        ShowWindow(st.pb_update, SW_SHOWNORMAL);
        let init_txt = format!("{}{}... 0%", tr.upd_downloading, release.version);
        st.set_text(st.lbl_update_status, &init_txt);
        SendMessageW(st.pb_update, PBM_SETPOS, 0, 0);

        st.set_enabled(st.btn_check_update, false);
        st.set_text(st.btn_check_update, "0%");

        if std::thread::Builder::new()
            .name("ds-win-update-dl".into())
            .spawn(move || {
                let alive_p = Arc::clone(&alive);
                let inbox_p = Arc::clone(&inbox);
                let ver = release.version.clone();
                let res = download_and_launch_installer(&release, hwnd_raw, |dl, total, stage| {
                    if !alive_p.load(Ordering::Acquire) {
                        return false;
                    }
                    let pct = match stage {
                        DownloadStage::LaunchingInstaller => 100u8,
                        DownloadStage::Downloading if total > 0 => ((dl * 95) / total).min(95) as u8,
                        DownloadStage::Downloading => {
                            let mb = dl as f64 / (1024.0 * 1024.0);
                            ((mb / 40.0) * 90.0).clamp(5.0, 92.0) as u8
                        }
                    };
                    if let Ok(mut b) = inbox_p.lock() {
                        b.update_progress = Some(UpdateProgress {
                            pct,
                            stage,
                            downloaded: dl,
                            total,
                            version: ver.clone(),
                        });
                    }
                    PostMessageW(hwnd_raw as Hwnd, WM_APP_UPDATE_PROGRESS, 0, 0);
                    true
                });
                if !alive.load(Ordering::Acquire) {
                    UPDATE_BUSY.store(false, Ordering::SeqCst);
                    return;
                }
                match res {
                    Ok(_) => {
                        mgr.push_log(format!(
                            "Launched silent updater for {} — restarting.",
                            release.tag_name
                        ));
                        PostMessageW(hwnd_raw as Hwnd, WM_QUIT_FOR_UPDATE, 0, 0);
                    }
                    Err(e) => {
                        if let Ok(mut b) = inbox.lock() {
                            b.update_dl = Some(Err(e));
                        }
                        PostMessageW(hwnd_raw as Hwnd, WM_APP_UPDATE_DL_DONE, 0, 0);
                    }
                }
            })
            .is_err()
        {
            UPDATE_BUSY.store(false, Ordering::SeqCst);
            st.update_in_progress = false;
            ShowWindow(st.lbl_update_status, SW_HIDE);
            ShowWindow(st.pb_update, SW_HIDE);
            ShowWindow(st.lbl_footer_status, SW_SHOWNORMAL);
            st.set_enabled(st.btn_check_update, true);
            st.set_text(st.btn_check_update, tr.btn_check_updates);
        }
    }

    unsafe fn handle_update_check_done(hwnd: Hwnd, ptr: *mut UiState) {
        if ptr.is_null() {
            UPDATE_BUSY.store(false, Ordering::SeqCst);
            return;
        }
        let item = (*ptr)
            .inbox
            .lock()
            .ok()
            .and_then(|mut b| b.update_check.take());
        let Some((silent, res)) = item else {
            UPDATE_BUSY.store(false, Ordering::SeqCst);
            return;
        };
        let lang = (*ptr).lang;
        let tr = strings(lang);
        let visible = IsWindowVisible(hwnd) != 0;

        match res {
            Ok(UpdateCheckOutcome::UpdateAvailable { current, release }) => {
                if silent && !visible {
                    // Never pop a modal owned by an invisible window — notify cleanly via tray balloon!
                    let st = &mut *ptr;
                    let title = format!("{} {}", tr.tray_update_avail_title, release.tag_name);
                    show_tray_balloon(hwnd, st, &title, tr.tray_update_avail_body);
                    UPDATE_BUSY.store(false, Ordering::SeqCst);
                    st.set_enabled(st.btn_check_update, true);
                    st.set_text(st.btn_check_update, tr.btn_check_updates);
                    return;
                }
                let size_mb = if release.installer_size > 0 {
                    format!(" ({:.1} MB)", release.installer_size as f64 / (1024.0 * 1024.0))
                } else {
                    String::new()
                };
                let prompt = format!(
                    "v{current}  ->  {}{size_mb}\n\n{}",
                    release.tag_name, tr.dlg_update_avail_fmt
                );
                // No `&mut UiState` live during modal MessageBoxW!
                let ans = MessageBoxW(
                    hwnd,
                    wide(&prompt).as_ptr(),
                    wide(tr.dlg_update_title).as_ptr(),
                    MB_YESNO | MB_ICONINFORMATION,
                );
                if ans == IDYES {
                    if release.installer_url.is_some() {
                        start_update_download(hwnd, &mut *ptr, release);
                        return;
                    } else {
                        open_url_in_browser(&release.html_url);
                    }
                }
            }
            Ok(UpdateCheckOutcome::UpToDate { current, .. }) => {
                if !silent {
                    let msg = format!("{} (v{current}).", tr.dlg_up_to_date);
                    MessageBoxW(
                        hwnd,
                        wide(&msg).as_ptr(),
                        wide(tr.dlg_update_title).as_ptr(),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
            }
            Ok(UpdateCheckOutcome::NoReleasesYet { .. }) => {
                if !silent {
                    MessageBoxW(
                        hwnd,
                        wide(tr.dlg_no_releases).as_ptr(),
                        wide(tr.dlg_update_title).as_ptr(),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
            }
            Err(e) => {
                if !silent {
                    let msg = format!("{}\n\n{e}", tr.dlg_update_fail_prefix);
                    MessageBoxW(
                        hwnd,
                        wide(&msg).as_ptr(),
                        wide(tr.dlg_update_title).as_ptr(),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
        }

        UPDATE_BUSY.store(false, Ordering::SeqCst);
        let st = &mut *ptr;
        st.set_enabled(st.btn_check_update, true);
        st.set_text(st.btn_check_update, strings(st.lang).btn_check_updates);
    }

    unsafe fn paint_background(hwnd: Hwnd, hdc: Hdc, st: &UiState) {
        let mut rc = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetClientRect(hwnd, &mut rc);
        FillRect(hdc, &rc, st.br_bg);

        let dpi = st.dpi;
        let sx = |v: i32| scale_px(v, dpi);

        // Top & Footer hairline dividers
        let pen_div = CreatePen(PS_SOLID, 1, RGB_CARD_BORDER);
        let old_p = SelectObject(hdc, pen_div);
        MoveToEx(hdc, sx(16), sx(43), null_mut());
        LineTo(hdc, sx(644), sx(43));
        MoveToEx(hdc, sx(16), sx(522), null_mut());
        LineTo(hdc, sx(644), sx(522));

        // Active tab blue underline indicator
        let (tx1, tx2) = match st.active_tab {
            0 => (344, 440),
            1 => (446, 542),
            _ => (548, 644),
        };
        let br_acc = CreateSolidBrush(RGB_ACCENT);
        let tab_bar = Rect {
            left: sx(tx1),
            top: sx(39),
            right: sx(tx2),
            bottom: sx(42),
        };
        FillRect(hdc, &tab_bar, br_acc);
        DeleteObject(br_acc);

        // Tab-specific rounded Dark-Mode cards
        let old_br = SelectObject(hdc, st.br_card);
        let cards: &[(i32, i32, i32, i32)] = match st.active_tab {
            0 => &[
                (16, 52, 644, 158),  // Connection & Controller
                (16, 168, 324, 258), // Drivers & Runtime
                (336, 168, 644, 258), // Live Latency & Link
                (16, 268, 644, 452), // Bluetooth Adapter & Link Health
            ],
            1 => &[
                (16, 52, 324, 298),  // Bridge & System
                (16, 308, 324, 514), // Triggers, Power & Lightbar
                (336, 52, 644, 308), // Audio & HD Haptics
                (336, 318, 644, 514), // Latency & Bluetooth
            ],
            _ => &[
                (16, 346, 644, 420), // Adaptive Triggers Test
                (16, 430, 644, 514), // Sound & HD Haptics Test
            ],
        };
        let rad = sx(10);
        for &(x1, y1, x2, y2) in cards {
            RoundRect(hdc, sx(x1), sx(y1), sx(x2), sx(y2), rad, rad);
        }

        SelectObject(hdc, old_br);
        SelectObject(hdc, old_p);
        DeleteObject(pen_div);
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        wparam: Wparam,
        lparam: Lparam,
    ) -> Lresult {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut UiState;
        if !ptr.is_null() {
            // Read field via raw pointer so re-entrant Win32 callbacks never alias `&mut UiState`
            let tcm = (*ptr).taskbar_created_msg;
            if tcm != 0 && msg == tcm {
                let st = &mut *ptr;
                st.tray_added = false;
                let _ = add_tray_icon(hwnd, st);
                return 0;
            }
        }

        match msg {
            WM_ERASEBKGND => {
                if !ptr.is_null() {
                    paint_background(hwnd, wparam as Hdc, &*ptr);
                    return 1;
                }
                0
            }
            WM_DPICHANGED => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    let new_dpi = (wparam & 0xFFFF) as u32;
                    if new_dpi >= 72 {
                        st.set_dpi(new_dpi);
                        let suggested = lparam as *const Rect;
                        let style =
                            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
                        let (ow, oh) = calc_outer_window_size(style, new_dpi);
                        if !suggested.is_null() {
                            let r = *suggested;
                            SetWindowPos(
                                hwnd,
                                null_mut(),
                                r.left,
                                r.top,
                                ow,
                                oh,
                                SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                        InvalidateRect(hwnd, null(), 1);
                    }
                }
                0
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                if !ptr.is_null() {
                    let st = &*ptr;
                    let hdc = wparam as Hdc;
                    let ctrl = lparam as Hwnd;
                    SetBkMode(hdc, TRANSPARENT);

                    let color = if ctrl == st.lbl_app_title {
                        RGB_ACCENT
                    } else if ctrl == st.lbl_conn_badge {
                        st.conn_badge_color
                    } else if ctrl == st.lbl_hidhide_state {
                        st.hidhide_color
                    } else if ctrl == st.lbl_bt_grade {
                        st.bt_grade_color
                    } else if ctrl == st.lbl_bt_advice {
                        st.bt_advice_color
                    } else if st.section_labels.contains(&ctrl) {
                        RGB_ACCENT
                    } else if st.muted_labels.contains(&ctrl) {
                        RGB_MUTED
                    } else {
                        RGB_TEXT
                    };
                    SetTextColor(hdc, color);

                    let on_card =
                        st.card_static_ctrls.contains(&ctrl) || st.card_bg_ctrls.contains(&ctrl);
                    if on_card {
                        SetBkColor(hdc, RGB_CARD);
                        return st.br_card as Lresult;
                    }
                    SetBkColor(hdc, RGB_BG);
                    return st.br_bg as Lresult;
                }
                0
            }
            WM_CTLCOLORLISTBOX => {
                if !ptr.is_null() {
                    let st = &*ptr;
                    let hdc = wparam as Hdc;
                    SetTextColor(hdc, RGB_TEXT);
                    SetBkColor(hdc, RGB_CTRL_BG);
                    return st.br_ctrl as Lresult;
                }
                0
            }
            WM_TIMER => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    if wparam == TIMER_REFRESH_ID {
                        if IsWindowVisible(hwnd) != 0 {
                            refresh_live_status(hwnd, st);
                        }
                    } else if wparam == TIMER_CANVAS_ID && st.active_tab == 2 {
                        // Lock-free connected check + lightweight live_input read (ZERO LoadLibrary!)
                        update_pad_canvas(
                            st.pad_canvas,
                            st.mgr.live_input(),
                            st.mgr.is_bt_connected(),
                            st.lang,
                        );
                    } else if wparam == TIMER_TRAY_RETRY_ID {
                        if st.tray_added || add_tray_icon(hwnd, st) {
                            KillTimer(hwnd, TIMER_TRAY_RETRY_ID);
                        }
                    }
                }
                0
            }
            WM_HSCROLL => {
                if !ptr.is_null() && (lparam as Hwnd) == (*ptr).sld_haptics {
                    let st = &mut *ptr;
                    let code = (wparam & 0xFFFF) as u16;
                    let commit = code == TB_ENDTRACK || code == TB_THUMBPOSITION;
                    sync_controls_to_settings(hwnd, st, commit);
                }
                0
            }
            WM_COMMAND => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    let id = (wparam & 0xFFFF) as u16;
                    let code = ((wparam >> 16) & 0xFFFF) as u16;
                    match id {
                        ID_TAB_MAIN if code == BN_CLICKED => set_active_tab(hwnd, st, 0),
                        ID_TAB_SETTINGS if code == BN_CLICKED => set_active_tab(hwnd, st, 1),
                        ID_TAB_TEST if code == BN_CLICKED => set_active_tab(hwnd, st, 2),

                        // Main tab actions (offloaded so UAC / usbip / BT queries never freeze UI thread)
                        ID_BTN_CLOAK if code == BN_CLICKED => {
                            spawn_main_action(hwnd, st, MainAction::Cloak);
                        }
                        ID_BTN_UNCLOAK if code == BN_CLICKED => {
                            spawn_main_action(hwnd, st, MainAction::Uncloak);
                        }
                        ID_BTN_INSTALL_DEPS if code == BN_CLICKED => {
                            spawn_driver_install(hwnd, st);
                        }
                        ID_BTN_OPTIMIZE_BT if code == BN_CLICKED => {
                            if st.mgr.settings().weak_bt_mode {
                                let _ = st.mgr.apply_low_latency_preset();
                            } else {
                                let _ = st.mgr.apply_weak_bt_optimization();
                            }
                            load_settings_into_controls(st);
                            refresh_live_status(hwnd, st);
                        }
                        ID_BTN_RECHECK_BT if code == BN_CLICKED => {
                            spawn_main_action(hwnd, st, MainAction::RecheckBt);
                        }
                        ID_BTN_POWER_OFF if code == BN_CLICKED => {
                            spawn_main_action(hwnd, st, MainAction::PowerOff);
                        }
                        ID_BTN_CHECK_UPDATE if code == BN_CLICKED => {
                            spawn_update_check(hwnd, st, false);
                        }
                        ID_BTN_CONFIG_AUDIO if code == BN_CLICKED => {
                            spawn_main_action(hwnd, st, MainAction::ConfigureAudio);
                        }
                        ID_BTN_REATTACH if code == BN_CLICKED => {
                            spawn_main_action(hwnd, st, MainAction::Reattach);
                        }
                        ID_BTN_TRAY if code == BN_CLICKED => {
                            hide_to_tray(hwnd, st);
                        }
                        ID_BTN_QUIT if code == BN_CLICKED => {
                            remove_tray_icon(hwnd, st);
                            DestroyWindow(hwnd);
                        }

                        // Settings checkboxes & combos
                        ID_CHK_ENABLED
                        | ID_CHK_AUTO_ATTACH
                        | ID_CHK_SYNTH_MAC
                        | ID_CHK_HIDHIDE
                        | ID_CHK_KEEPALIVE
                        | ID_CHK_STARTUP
                        | ID_CHK_MIN_TRAY
                        | ID_CHK_AUTO_UPDATES
                        | ID_CHK_SPEAKER
                        | ID_CHK_MUTE_SILENT
                        | ID_CHK_MIC_DUPLEX
                        | ID_CHK_DOUBLE_0X39
                        | ID_CHK_FOOTSTEP_BOOST
                        | ID_CHK_WEAK_BT
                            if code == BN_CLICKED =>
                        {
                            sync_controls_to_settings(hwnd, st, true);
                        }
                        ID_CMB_LANG
                        | ID_CMB_IDLE_OFF
                        | ID_CMB_TRIG_CAP
                        | ID_CMB_LIGHTBAR
                        | ID_CMB_IDLE_LIGHTBAR
                        | ID_CMB_LED_BRIGHT
                        | ID_CMB_BT_BUF
                        | ID_CMB_MAX_LAT
                            if code == CBN_SELCHANGE =>
                        {
                            sync_controls_to_settings(hwnd, st, true);
                        }
                        ID_BTN_RESET if code == BN_CLICKED => {
                            let mut def = BridgeSettings::default();
                            def.language = st.lang.code().to_string();
                            let _ = set_start_with_windows(false);
                            st.mgr.update_settings(def);
                            load_settings_into_controls(st);
                            refresh_live_status(hwnd, st);
                        }
                        ID_BTN_LOW_LAT if code == BN_CLICKED => {
                            let _ = st.mgr.apply_low_latency_preset();
                            load_settings_into_controls(st);
                            refresh_live_status(hwnd, st);
                        }

                        // Test tab actions
                        ID_TEST_BTN_APPLY_TRIG if code == BN_CLICKED => {
                            let l2 = TriggerPreset::from_index(get_combo(st.cmb_test_l2));
                            let r2 = TriggerPreset::from_index(get_combo(st.cmb_test_r2));
                            let _ = st.mgr.test_apply_triggers(l2, r2);
                            refresh_live_status(hwnd, st);
                        }
                        ID_TEST_BTN_CLEAR_TRIG if code == BN_CLICKED => {
                            SendMessageW(st.cmb_test_l2, CB_SETCURSEL, 0, 0);
                            SendMessageW(st.cmb_test_r2, CB_SETCURSEL, 0, 0);
                            let _ = st.mgr.test_apply_triggers(TriggerPreset::Off, TriggerPreset::Off);
                            refresh_live_status(hwnd, st);
                        }
                        ID_TEST_BTN_CHIME if code == BN_CLICKED => {
                            let _ = st.mgr.test_play_sound(TestSoundKind::SpeakerChime);
                            refresh_live_status(hwnd, st);
                        }
                        ID_TEST_BTN_HAPTICS if code == BN_CLICKED => {
                            let _ = st.mgr.test_play_sound(TestSoundKind::HapticsSweep);
                            refresh_live_status(hwnd, st);
                        }
                        ID_TEST_BTN_FOOTSTEPS if code == BN_CLICKED => {
                            let _ = st.mgr.test_play_sound(TestSoundKind::FootstepRain);
                            refresh_live_status(hwnd, st);
                        }
                        ID_TEST_BTN_RUMBLE if code == BN_CLICKED => {
                            let _ = st.mgr.test_play_sound(TestSoundKind::ClassicRumble);
                            refresh_live_status(hwnd, st);
                        }
                        ID_TEST_BTN_LIGHTBAR if code == BN_CLICKED => {
                            let _ = st.mgr.test_cycle_lightbar();
                            refresh_live_status(hwnd, st);
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_APP_ACTION_DONE => {
                let mut modal: Option<(String, Result<String, String>)> = None;
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    st.action_in_progress = false;
                    modal = st.inbox.lock().ok().and_then(|mut b| b.action_modal.take());
                    refresh_live_status(hwnd, st);
                }
                if let Some((title, res)) = modal {
                    let owner = if IsWindowVisible(hwnd) != 0 {
                        hwnd
                    } else {
                        null_mut()
                    };
                    let fg = if owner.is_null() { MB_SETFOREGROUND } else { 0 };
                    let title_w = wide(&title);
                    match res {
                        Ok(msg) => {
                            MessageBoxW(
                                owner,
                                wide(&msg).as_ptr(),
                                title_w.as_ptr(),
                                MB_OK | MB_ICONINFORMATION | fg,
                            );
                        }
                        Err(e) => {
                            MessageBoxW(
                                owner,
                                wide(&e).as_ptr(),
                                title_w.as_ptr(),
                                MB_OK | MB_ICONWARNING | fg,
                            );
                        }
                    }
                }
                0
            }
            WM_APP_DRIVER_DONE => {
                let mut modal: Option<(Result<DriverInstallOutcome, String>, &'static str)> = None;
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    st.driver_install_in_progress = false;
                    let res = st.inbox.lock().ok().and_then(|mut b| b.driver_res.take());
                    refresh_live_status(hwnd, st);
                    if let Some(r) = res {
                        modal = Some((r, strings(st.lang).dlg_drivers_title));
                    }
                }
                if let Some((r, dlg_title)) = modal {
                    let owner = if IsWindowVisible(hwnd) != 0 {
                        hwnd
                    } else {
                        null_mut()
                    };
                    let fg = if owner.is_null() { MB_SETFOREGROUND } else { 0 };
                    let title = wide(dlg_title);
                    match r {
                        Ok(out) => {
                            let body = wide(&out.message);
                            MessageBoxW(
                                owner,
                                body.as_ptr(),
                                title.as_ptr(),
                                MB_OK | MB_ICONINFORMATION | fg,
                            );
                        }
                        Err(e) => {
                            let body = wide(&e);
                            MessageBoxW(
                                owner,
                                body.as_ptr(),
                                title.as_ptr(),
                                MB_OK | MB_ICONWARNING | fg,
                            );
                        }
                    }
                }
                0
            }
            WM_APP_UPDATE_CHECK_DONE => {
                handle_update_check_done(hwnd, ptr);
                0
            }
            WM_APP_UPDATE_PROGRESS => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    if let Some(prog) = st.inbox.lock().ok().and_then(|mut b| b.update_progress.take()) {
                        let tr = strings(st.lang);
                        let txt = match prog.stage {
                            DownloadStage::LaunchingInstaller => tr.upd_installing.to_string(),
                            DownloadStage::Downloading if prog.total > 0 => {
                                format!("{}{}... {}%", tr.upd_downloading, prog.version, prog.pct)
                            }
                            DownloadStage::Downloading => {
                                let mb = prog.downloaded as f64 / (1024.0 * 1024.0);
                                format!("{}{}... {:.1} MB", tr.upd_downloading, prog.version, mb)
                            }
                        };
                        st.set_text(st.lbl_update_status, &txt);
                        SendMessageW(st.pb_update, PBM_SETPOS, prog.pct as usize, 0);
                        st.set_text(st.btn_check_update, &format!("{}%", prog.pct));
                    }
                }
                0
            }
            WM_APP_UPDATE_DL_DONE => {
                UPDATE_BUSY.store(false, Ordering::SeqCst);
                let mut err_modal: Option<(String, &'static str)> = None;
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    let tr = strings(st.lang);
                    st.update_in_progress = false;
                    ShowWindow(st.lbl_update_status, SW_HIDE);
                    ShowWindow(st.pb_update, SW_HIDE);
                    ShowWindow(st.lbl_footer_status, SW_SHOWNORMAL);
                    st.set_enabled(st.btn_check_update, true);
                    st.set_text(st.btn_check_update, tr.btn_check_updates);
                    if let Some(Err(e)) = st.inbox.lock().ok().and_then(|mut b| b.update_dl.take()) {
                        err_modal = Some((e, tr.dlg_update_title));
                    }
                }
                if let Some((e, title)) = err_modal {
                    let owner = if IsWindowVisible(hwnd) != 0 {
                        hwnd
                    } else {
                        null_mut()
                    };
                    let fg = if owner.is_null() { MB_SETFOREGROUND } else { 0 };
                    MessageBoxW(
                        owner,
                        wide(&e).as_ptr(),
                        wide(title).as_ptr(),
                        MB_OK | MB_ICONWARNING | fg,
                    );
                }
                0
            }
            WM_TRAYICON => {
                if !ptr.is_null() {
                    let ev = (lparam as u32) & 0xFFFF;
                    match ev {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT | NIN_KEYSELECT => {
                            show_main_window(hwnd, &mut *ptr);
                        }
                        WM_RBUTTONUP | WM_CONTEXTMENU => {
                            show_tray_menu(hwnd, ptr);
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_SHOW_EXISTING => {
                if !ptr.is_null() {
                    show_main_window(hwnd, &mut *ptr);
                }
                0
            }
            WM_QUIT_FOR_UPDATE => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    st.silent_upgraded = true;
                    remove_tray_icon(hwnd, st);
                }
                DestroyWindow(hwnd);
                0
            }
            WM_CLOSE => {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    if !st.silent_upgraded && st.mgr.settings().minimize_to_tray {
                        hide_to_tray(hwnd, st);
                        return 0;
                    }
                    remove_tray_icon(hwnd, st);
                }
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_REFRESH_ID);
                KillTimer(hwnd, TIMER_CANVAS_ID);
                KillTimer(hwnd, TIMER_TRAY_RETRY_ID);
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    remove_tray_icon(hwnd, st);
                    st.alive.store(false, Ordering::SeqCst);
                }
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn focus_existing_window() {
        unsafe {
            let cls = wide("DualSenseBridgeWin32SettingsWnd");
            let existing = FindWindowW(cls.as_ptr(), null());
            if !existing.is_null() {
                PostMessageW(existing, WM_SHOW_EXISTING, 0, 0);
            }
        }
    }

    pub fn run_settings_gui(mgr: Arc<BridgeManager>, start_minimized: bool) {
        unsafe {
            let icc = InitCommonControlsEx {
                dw_size: size_of::<InitCommonControlsEx>() as u32,
                dw_icc: ICC_BAR_CLASSES | ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS,
            };
            InitCommonControlsEx(&icc);

            let h_inst = GetModuleHandleW(null());
            let cls_name = wide("DualSenseBridgeWin32SettingsWnd");

            let sm_cx = GetSystemMetrics(SM_CXSMICON).max(16);
            let sm_cy = GetSystemMetrics(SM_CYSMICON).max(16);
            let big_cx = GetSystemMetrics(SM_CXICON).max(32);
            let big_cy = GetSystemMetrics(SM_CYICON).max(32);

            let wc = WndClassExW {
                cb_size: size_of::<WndClassExW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfn_wnd_proc: wnd_proc,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: h_inst,
                h_icon: LoadImageW(
                    h_inst,
                    IDI_APP_ICON as *const u16,
                    IMAGE_ICON,
                    big_cx,
                    big_cy,
                    LR_DEFAULTCOLOR | LR_SHARED,
                ),
                h_cursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: cls_name.as_ptr(),
                h_icon_sm: LoadImageW(
                    h_inst,
                    IDI_APP_ICON as *const u16,
                    IMAGE_ICON,
                    sm_cx,
                    sm_cy,
                    LR_DEFAULTCOLOR | LR_SHARED,
                ),
            };
            RegisterClassExW(&wc);

            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
            let (init_w, init_h) = calc_outer_window_size(style, 96);
            let title = wide(&format!("DualSense Bridge v{APP_VERSION}"));
            let hwnd = CreateWindowExW(
                0,
                cls_name.as_ptr(),
                title.as_ptr(),
                style,
                140,
                80,
                init_w,
                init_h,
                null_mut(),
                null_mut(),
                h_inst,
                null_mut(),
            );
            if hwnd.is_null() {
                return;
            }

            let dpi = query_dpi_for_window(hwnd);
            let (outer_w, outer_h) = calc_outer_window_size(style, dpi);
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                outer_w,
                outer_h,
                SWP_NOZORDER | SWP_NOACTIVATE | 0x0002, // SWP_NOMOVE
            );

            // Windows 11 Immersive Dark Titlebar
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const c_void,
                size_of::<i32>() as u32,
            );
            let cap_col: u32 = RGB_BG;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                &cap_col as *const u32 as *const c_void,
                size_of::<u32>() as u32,
            );

            let state = Box::new(UiState::new(Arc::clone(&mgr), h_inst, dpi));
            let state_ptr = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

            // Allow tray & single-instance wakeup messages across UIPI
            let _ = ChangeWindowMessageFilterEx(hwnd, WM_TRAYICON, MSGFLT_ALLOW, null_mut());
            let _ = ChangeWindowMessageFilterEx(hwnd, WM_SHOW_EXISTING, MSGFLT_ALLOW, null_mut());
            let tcm = (*state_ptr).taskbar_created_msg;
            if tcm != 0 {
                let _ = ChangeWindowMessageFilterEx(hwnd, tcm, MSGFLT_ALLOW, null_mut());
            }

            build_controls(hwnd, h_inst, &mut *state_ptr);
            if !add_tray_icon(hwnd, &mut *state_ptr) {
                SetTimer(hwnd, TIMER_TRAY_RETRY_ID, 2000, null());
            }
            refresh_live_status(hwnd, &mut *state_ptr);

            if start_minimized {
                ShowWindow(hwnd, SW_HIDE);
            } else {
                ShowWindow(hwnd, SW_SHOWNORMAL);
                UpdateWindow(hwnd);
                SetTimer(hwnd, TIMER_REFRESH_ID, 500, null());
            }

            if mgr.settings().auto_check_updates {
                spawn_update_check(hwnd, &mut *state_ptr, true);
            }

            let mut msg: Msg = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if IsDialogMessageW(hwnd, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            drop(Box::from_raw(state_ptr));
            shutdown_gdiplus();
        }
    }
}

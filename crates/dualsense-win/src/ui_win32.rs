//! Native Windows 11 Dark-Mode Win32 Settings Window & System Tray UI (zero external crates).
//! Pure driver settings & live bridge status — NO games or showcase bloat.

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
            "DualSenseBridge Win32 Settings GUI is Windows-only. \
             Use `--cli` or `--selftest` on macOS/Linux."
        );
    }

    pub fn focus_existing_window() {}
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::{c_void, OsStr};
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};

    use dualsense_usbip::LightbarMode;

    use crate::bridge::{TestSoundKind, TriggerPreset};
    use crate::pad_canvas_win32::{create_pad_canvas, update_pad_canvas};
    use crate::updater::{
        check_for_updates, download_and_launch_installer, open_url_in_browser, UpdateCheckOutcome,
        APP_VERSION,
    };
    use crate::win_system::set_start_with_windows;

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
    const TBS_HORZ: u32 = 0x0000;
    const TBS_AUTOTICKS: u32 = 0x0001;

    const WM_NULL: u32 = 0x0000;
    const WM_CREATE: u32 = 0x0001;
    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_SETFONT: u32 = 0x0030;
    const WM_CONTEXTMENU: u32 = 0x007B;
    const WM_COMMAND: u32 = 0x0111;
    const WM_TIMER: u32 = 0x0113;
    const WM_HSCROLL: u32 = 0x0114;
    const WM_CTLCOLORBTN: u32 = 0x0135;
    const WM_CTLCOLORSTATIC: u32 = 0x0138;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const NIN_SELECT: u32 = 0x0400;
    const WM_APP: u32 = 0x8000;
    const WM_TRAYICON: u32 = WM_APP + 1;
    const WM_SHOW_EXISTING: u32 = WM_APP + 2;
    const WM_QUIT_FOR_UPDATE: u32 = WM_APP + 3;
    const MSGFLT_ALLOW: u32 = 1;

    const BM_GETCHECK: u32 = 0x00F0;
    const BM_SETCHECK: u32 = 0x00F1;
    const BST_CHECKED: usize = 1;
    const BST_UNCHECKED: usize = 0;

    const CB_ADDSTRING: u32 = 0x0143;
    const CB_GETCURSEL: u32 = 0x0147;
    const CB_SETCURSEL: u32 = 0x014E;
    const CBN_SELCHANGE: u16 = 1;
    const BN_CLICKED: u16 = 0;

    const TBM_GETPOS: u32 = 0x0400;
    const TBM_SETPOS: u32 = 0x0405;
    const TBM_SETRANGEMIN: u32 = 0x0407;
    const TBM_SETRANGEMAX: u32 = 0x0408;
    const TBM_SETTICFREQ: u32 = 0x0414;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;

    const GWLP_USERDATA: i32 = -21;
    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const SM_CXSMICON: i32 = 49;
    const SM_CYSMICON: i32 = 50;
    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTCOLOR: u32 = 0x0000_0000;

    const IDC_ARROW: *const u16 = 32512 as *const u16;
    const IDI_APPLICATION: *const u16 = 32512 as *const u16;
    const CS_HREDRAW: u32 = 0x0002;
    const CS_VREDRAW: u32 = 0x0001;
    const ICC_STANDARD_CLASSES: u32 = 0x0000_4000;
    const ICC_BAR_CLASSES: u32 = 0x0000_0004;

    const NIM_ADD: u32 = 0x0000_0000;
    const NIM_MODIFY: u32 = 0x0000_0001;
    const NIM_DELETE: u32 = 0x0000_0002;
    const NIF_MESSAGE: u32 = 0x0000_0001;
    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;
    const NIF_INFO: u32 = 0x0000_0010;
    const NIF_SHOWTIP: u32 = 0x0000_0080;
    const NIIF_INFO: u32 = 0x0000_0001;

    const MF_STRING: u32 = 0x0000_0000;
    const MF_SEPARATOR: u32 = 0x0000_0800;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_BOTTOMALIGN: u32 = 0x0020;

    const TRANSPARENT: i32 = 1;
    const FW_NORMAL: i32 = 400;
    const FW_SEMIBOLD: i32 = 600;
    const FW_BOLD: i32 = 700;
    const DEFAULT_CHARSET: u32 = 1;
    const CLEARTYPE_QUALITY: u32 = 5;
    const DEFAULT_PITCH: u32 = 0;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_USE_IMMERSIVE_DARK_MODE_OLD: u32 = 19;

    const TIMER_REFRESH_ID: usize = 1;
    const TIMER_CANVAS_ID: usize = 2;
    const TRAY_UID: u32 = 1001;

    // Control IDs
    const ID_CHK_ENABLE: u16 = 101;
    const ID_CHK_AUTO_ATTACH: u16 = 102;
    const ID_CHK_SYNTH_MAC: u16 = 103;
    const ID_CHK_HIDHIDE: u16 = 104;
    const ID_CHK_KEEPALIVE: u16 = 105;
    const ID_CHK_START_WIN: u16 = 106;
    const ID_CHK_MIN_TRAY: u16 = 107;
    const ID_CHK_SPEAKER: u16 = 108;
    const ID_CHK_MUTE_SILENT: u16 = 109;
    const ID_CHK_MIC_DUPLEX: u16 = 110;
    const ID_CHK_DOUBLE_0X39: u16 = 111;
    const ID_CHK_FOOTSTEP_BOOST: u16 = 112;

    const ID_CMB_IDLE: u16 = 201;
    const ID_CMB_TRIGGER_CAP: u16 = 202;
    const ID_CMB_LIGHTBAR: u16 = 203;
    const ID_CMB_LED_BRIGHT: u16 = 204;
    const ID_CMB_BT_BUF: u16 = 205;
    const ID_CMB_MAX_LAT: u16 = 206;

    const ID_SLD_HAPTICS: u16 = 301;

    const ID_BTN_REATTACH: u16 = 401;
    const ID_BTN_CLOAK: u16 = 402;
    const ID_BTN_UNCLOAK: u16 = 403;
    const ID_BTN_POWEROFF: u16 = 404;
    const ID_BTN_QUIT: u16 = 405;
    const ID_BTN_INSTALL_DEPS: u16 = 406;
    const ID_BTN_CHECK_UPDATE: u16 = 407;

    const ID_TRAY_OPEN: u16 = 501;
    const ID_TRAY_REATTACH: u16 = 502;
    const ID_TRAY_POWEROFF: u16 = 503;
    const ID_TRAY_QUIT: u16 = 504;
    const ID_TRAY_INSTALL_DEPS: u16 = 505;
    const ID_TRAY_CHECK_UPDATE: u16 = 506;

    const ID_TAB_SETTINGS: u16 = 601;
    const ID_TAB_TEST: u16 = 602;

    const ID_TEST_CMB_L2: u16 = 701;
    const ID_TEST_CMB_R2: u16 = 702;
    const ID_TEST_BTN_APPLY_TRIG: u16 = 703;
    const ID_TEST_BTN_RESET_TRIG: u16 = 704;
    const ID_TEST_BTN_SPEAKER: u16 = 705;
    const ID_TEST_BTN_HAPTICS: u16 = 706;
    const ID_TEST_BTN_FOOTSTEP: u16 = 707;
    const ID_TEST_BTN_RUMBLE: u16 = 708;

    const MB_OK: u32 = 0x0000_0000;
    const MB_YESNO: u32 = 0x0000_0004;
    const MB_ICONQUESTION: u32 = 0x0000_0020;
    const MB_ICONWARNING: u32 = 0x0000_0030;
    const MB_ICONINFORMATION: u32 = 0x0000_0040;
    const IDYES: i32 = 6;

    const RGB_BG: u32 = 0x001B_1614; // RGB(20, 22, 27)
    const RGB_CARD: u32 = 0x0028_211D; // RGB(29, 33, 40)
    const RGB_TEXT: u32 = 0x00F5_F2EE; // RGB(238, 242, 245)
    const RGB_MUTED: u32 = 0x00B8_A696; // RGB(150, 166, 184)
    const RGB_ACCENT: u32 = 0x00FF_A245; // RGB(69, 162, 255)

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
        u_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: Hicon,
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
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, nCmdShow: i32) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn GetSystemMetrics(nIndex: i32) -> i32;
        fn LoadCursorW(hInst: Hinstance, name: *const u16) -> Hcursor;
        fn LoadIconW(hInst: Hinstance, name: *const u16) -> Hicon;
        fn LoadImageW(
            hInst: Hinstance,
            name: *const u16,
            r#type: u32,
            cx: i32,
            cy: i32,
            fuLoad: u32,
        ) -> Hicon;
        fn DestroyIcon(hIcon: Hicon) -> i32;
        fn FindWindowW(lpClassName: *const u16, lpWindowName: *const u16) -> Hwnd;
        fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> i32;
        fn RegisterWindowMessageW(lpString: *const u16) -> u32;
        fn ChangeWindowMessageFilterEx(
            hwnd: Hwnd,
            message: u32,
            action: u32,
            pChangeFilterStruct: *mut c_void,
        ) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
        fn SetWindowTextW(hwnd: Hwnd, lpString: *const u16) -> i32;
        fn SetTimer(hwnd: Hwnd, id: usize, elapse: u32, func: *const c_void) -> usize;
        fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn FillRect(hdc: Hdc, lprc: *const Rect, hbr: Hbrush) -> i32;
        fn GetCursorPos(pt: *mut Point) -> i32;
        fn CreatePopupMenu() -> Hmenu;
        fn AppendMenuW(hMenu: Hmenu, uFlags: u32, uIDNewItem: usize, lpNewItem: *const u16) -> i32;
        fn TrackPopupMenu(
            hMenu: Hmenu,
            uFlags: u32,
            x: i32,
            y: i32,
            nReserved: i32,
            hwnd: Hwnd,
            prcRect: *const Rect,
        ) -> i32;
        fn DestroyMenu(hMenu: Hmenu) -> i32;
        fn SetWindowLongPtrW(hwnd: Hwnd, nIndex: i32, dwNewLong: isize) -> isize;
        fn GetWindowLongPtrW(hwnd: Hwnd, nIndex: i32) -> isize;
        fn GetDlgItem(hwnd: Hwnd, nIDDlgItem: i32) -> Hwnd;
        fn GetDlgCtrlID(hwnd: Hwnd) -> i32;
        fn MessageBoxW(
            hwnd: Hwnd,
            lpText: *const u16,
            lpCaption: *const u16,
            uType: u32,
        ) -> i32;
        fn EnableWindow(hwnd: Hwnd, bEnable: i32) -> i32;
        fn InvalidateRect(hwnd: Hwnd, lpRect: *const Rect, bErase: i32) -> i32;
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

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dwMessage: u32, lpData: *mut NotifyIconDataW) -> i32;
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

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    struct UiState {
        mgr: Arc<BridgeManager>,
        h_inst: Hinstance,
        bg_brush: Hbrush,
        card_brush: Hbrush,
        accent_brush: Hbrush,
        font_title: Hfont,
        font_section: Hfont,
        font_body: Hfont,
        font_small: Hfont,
        lbl_ctrl: Hwnd,
        lbl_usb: Hwnd,
        lbl_stats: Hwnd,
        lbl_deps: Hwnd,
        lbl_status: Hwnd,
        lbl_gain: Hwnd,
        sld_haptics: Hwnd,
        btn_install_deps: Hwnd,
        pad_canvas: Hwnd,
        active_tab: usize,
        settings_ctrls: Vec<Hwnd>,
        test_ctrls: Vec<Hwnd>,
        card_labels: Vec<Hwnd>,
        accent_labels: Vec<Hwnd>,
        muted_labels: Vec<Hwnd>,
        tray_icon: Hicon,
        tray_icon_owned: bool,
        tray_added: bool,
        tray_balloon_shown: bool,
        wm_taskbar_created: u32,
        updating: bool,
    }

    impl UiState {
        fn new(mgr: Arc<BridgeManager>, h_inst: Hinstance) -> Self {
            unsafe {
                let face = wide("Segoe UI");
                let bg_brush = CreateSolidBrush(RGB_BG);
                let card_brush = CreateSolidBrush(RGB_CARD);
                let accent_brush = CreateSolidBrush(RGB_ACCENT);
                let font_title = CreateFontW(
                    -18, 0, 0, 0, FW_BOLD, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY,
                    DEFAULT_PITCH, face.as_ptr(),
                );
                let font_section = CreateFontW(
                    -14, 0, 0, 0, FW_SEMIBOLD, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY,
                    DEFAULT_PITCH, face.as_ptr(),
                );
                let font_body = CreateFontW(
                    -13, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY,
                    DEFAULT_PITCH, face.as_ptr(),
                );
                let font_small = CreateFontW(
                    -12, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY,
                    DEFAULT_PITCH, face.as_ptr(),
                );
                Self {
                    mgr,
                    h_inst,
                    bg_brush,
                    card_brush,
                    accent_brush,
                    font_title,
                    font_section,
                    font_body,
                    font_small,
                    lbl_ctrl: null_mut(),
                    lbl_usb: null_mut(),
                    lbl_stats: null_mut(),
                    lbl_deps: null_mut(),
                    lbl_status: null_mut(),
                    lbl_gain: null_mut(),
                    sld_haptics: null_mut(),
                    btn_install_deps: null_mut(),
                    pad_canvas: null_mut(),
                    active_tab: 0,
                    settings_ctrls: Vec::new(),
                    test_ctrls: Vec::new(),
                    card_labels: Vec::new(),
                    accent_labels: Vec::new(),
                    muted_labels: Vec::new(),
                    tray_icon: null_mut(),
                    tray_icon_owned: false,
                    tray_added: false,
                    tray_balloon_shown: false,
                    wm_taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                    updating: false,
                }
            }
        }
    }

    impl Drop for UiState {
        fn drop(&mut self) {
            unsafe {
                if self.tray_icon_owned && !self.tray_icon.is_null() {
                    DestroyIcon(self.tray_icon);
                }
                DeleteObject(self.bg_brush);
                DeleteObject(self.card_brush);
                DeleteObject(self.accent_brush);
                DeleteObject(self.font_title);
                DeleteObject(self.font_section);
                DeleteObject(self.font_body);
                DeleteObject(self.font_small);
            }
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
        hwnd
    }

    unsafe fn make_combo(
        parent: Hwnd,
        h_inst: Hinstance,
        id: u16,
        x: i32,
        y: i32,
        w: i32,
        font: Hfont,
        items: &[&str],
        selected: usize,
    ) -> Hwnd {
        let cls = wide("COMBOBOX");
        let empty = wide("");
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST,
            x,
            y,
            w,
            180,
            parent,
            id as usize as Hmenu,
            h_inst,
            null_mut(),
        );
        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        for item in items {
            let w_item = wide(item);
            SendMessageW(hwnd, CB_ADDSTRING, 0, w_item.as_ptr() as Lparam);
        }
        SendMessageW(hwnd, CB_SETCURSEL, selected, 0);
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
    ) -> Hwnd {
        let cls = wide("BUTTON");
        let txt = wide(text);
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON,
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

    unsafe fn load_app_icon(h_inst: Hinstance) -> Hicon {
        let custom = LoadIconW(h_inst, 1 as *const u16);
        if !custom.is_null() {
            custom
        } else {
            LoadIconW(null_mut(), IDI_APPLICATION)
        }
    }

    unsafe fn load_small_icon(h_inst: Hinstance) -> (Hicon, bool) {
        let cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let cy = GetSystemMetrics(SM_CYSMICON).max(16);
        let small = LoadImageW(h_inst, 1 as *const u16, IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR);
        if !small.is_null() {
            (small, true)
        } else {
            (load_app_icon(h_inst), false)
        }
    }

    unsafe fn add_tray_icon(hwnd: Hwnd, st: &mut UiState) -> bool {
        if st.tray_icon.is_null() {
            let (ico, owned) = load_small_icon(st.h_inst);
            st.tray_icon = ico;
            st.tray_icon_owned = owned;
        }
        let mut nid: NotifyIconDataW = zeroed();
        nid.cb_size = size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = TRAY_UID;
        nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        nid.u_callback_message = WM_TRAYICON;
        nid.h_icon = st.tray_icon;
        let tip = wide("DualSense Bridge — Click to Open");
        let copy_len = tip.len().min(nid.sz_tip.len());
        nid.sz_tip[..copy_len].copy_from_slice(&tip[..copy_len]);
        Shell_NotifyIconW(NIM_ADD, &mut nid) != 0
    }

    unsafe fn show_tray_minimized_balloon(hwnd: Hwnd) {
        let mut nid: NotifyIconDataW = zeroed();
        nid.cb_size = size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = TRAY_UID;
        nid.u_flags = NIF_INFO;
        nid.dw_info_flags = NIIF_INFO;
        let title = wide("DualSense Bridge");
        let t_len = title.len().min(nid.sz_info_title.len());
        nid.sz_info_title[..t_len].copy_from_slice(&title[..t_len]);
        let body = wide("Still running in the system tray (bottom-right ^). Click the DualSense icon anytime to reopen.");
        let b_len = body.len().min(nid.sz_info.len());
        nid.sz_info[..b_len].copy_from_slice(&body[..b_len]);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &mut nid);
    }

    unsafe fn restore_and_focus_window(hwnd: Hwnd, st: Option<&UiState>) {
        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
        if let Some(st) = st {
            if st.active_tab == 1 {
                SetTimer(hwnd, TIMER_CANVAS_ID, 33, null());
            }
        }
    }

    unsafe fn remove_tray_icon(hwnd: Hwnd) {
        let mut nid: NotifyIconDataW = zeroed();
        nid.cb_size = size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = TRAY_UID;
        let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
    }

    unsafe fn show_tray_menu(hwnd: Hwnd) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let open_s = wide("Open DualSense Bridge");
        let update_s = wide(&format!("Check for Updates (v{APP_VERSION})..."));
        let install_s = wide("Install Missing Drivers (usbip + HidHide)");
        let reattach_s = wide("Re-Attach Virtual USB");
        let pwr_s = wide("Power Off Controller");
        let quit_s = wide("Quit DualSense Bridge");

        AppendMenuW(menu, MF_STRING, ID_TRAY_OPEN as usize, open_s.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_TRAY_CHECK_UPDATE as usize, update_s.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_TRAY_INSTALL_DEPS as usize, install_s.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_TRAY_REATTACH as usize, reattach_s.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_TRAY_POWEROFF as usize, pwr_s.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, ID_TRAY_QUIT as usize, quit_s.as_ptr());

        let mut pt = Point { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }

    unsafe fn populate_controls(hwnd: Hwnd, st: &mut UiState) {
        let s = st.mgr.settings();
        let h_inst = st.h_inst;

        // Title header
        let h_title = make_label(
            hwnd,
            h_inst,
            &format!("DualSense Bridge v{APP_VERSION}  —  Windows Driver Settings"),
            20,
            12,
            600,
            24,
            st.font_title,
        );
        st.accent_labels.push(h_title);

        let h_sub = make_label(
            hwnd,
            h_inst,
            "Native USB DualSense Driver over Bluetooth — Adaptive Triggers, HD Haptics & Audio",
            20,
            36,
            600,
            18,
            st.font_small,
        );
        st.muted_labels.push(h_sub);

        // Live status panel lines (card background painted in WM_ERASEBKGND)
        st.lbl_ctrl = make_label(hwnd, h_inst, "Controller: Waiting...", 30, 66, 584, 18, st.font_section);
        st.lbl_usb = make_label(hwnd, h_inst, "Virtual USB: Initializing...", 30, 86, 584, 18, st.font_body);
        st.lbl_stats = make_label(hwnd, h_inst, "Packets: —", 30, 106, 456, 18, st.font_small);
        st.lbl_deps = make_label(hwnd, h_inst, "Drivers: Probing...", 30, 124, 456, 18, st.font_small);
        st.lbl_status = make_label(hwnd, h_inst, "Status: Ready", 30, 144, 584, 18, st.font_small);
        st.btn_install_deps = make_button(
            hwnd,
            h_inst,
            ID_BTN_INSTALL_DEPS,
            "Install Drivers",
            494,
            114,
            120,
            26,
            st.font_small,
        );
        st.card_labels.extend_from_slice(&[
            st.lbl_ctrl,
            st.lbl_usb,
            st.lbl_stats,
            st.lbl_deps,
            st.lbl_status,
        ]);
        st.muted_labels.extend_from_slice(&[st.lbl_stats, st.lbl_deps, st.lbl_status]);

        // --- Tab Bar (Settings | Hardware Test | Check Updates) ---
        make_button(hwnd, h_inst, ID_TAB_SETTINGS, "Settings", 20, 176, 136, 26, st.font_section);
        make_button(hwnd, h_inst, ID_TAB_TEST, "Hardware Test", 162, 176, 148, 26, st.font_section);
        make_button(hwnd, h_inst, ID_BTN_CHECK_UPDATE, "Check Updates", 494, 176, 126, 26, st.font_small);

        // =========================================================================
        // TAB 0: Settings (Bridge & Connection + HD Haptics & Controller Audio)
        // =========================================================================
        let lx = 20;
        let lw = 290;
        let y_off = 38;
        let sec_l = make_label(hwnd, h_inst, "Bridge & Connection", lx, 180 + y_off, lw, 20, st.font_section);
        st.accent_labels.push(sec_l);
        st.settings_ctrls.push(sec_l);

        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_ENABLE, "Enable Virtual USB Bridge", lx, 206 + y_off, lw, st.font_body, s.bridge_enabled));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_AUTO_ATTACH, "Auto-Attach Virtual USB (usbip-win2)", lx, 232 + y_off, lw, st.font_body, s.auto_attach_usbip));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_SYNTH_MAC, "Synthetic USB MAC (Prevents BT Disconnect)", lx, 258 + y_off, lw, st.font_body, s.synthetic_mac));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_HIDHIDE, "HidHide: Cloak Raw BT Controller", lx, 284 + y_off, lw, st.font_body, s.hidhide_cloak_bt));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_KEEPALIVE, "Keep-Alive (Prevent Controller Sleep)", lx, 310 + y_off, lw, st.font_body, s.keepalive_enabled));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_START_WIN, "Start with Windows (Minimized)", lx, 336 + y_off, lw, st.font_body, s.start_with_windows));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_MIN_TRAY, "Minimize to System Tray on Close", lx, 362 + y_off, lw, st.font_body, s.minimize_to_tray));

        let l_idle = make_label(hwnd, h_inst, "Idle Auto Power-Off:", lx, 394 + y_off, lw, 18, st.font_small);
        st.muted_labels.push(l_idle);
        st.settings_ctrls.push(l_idle);
        let idle_idx = match s.idle_power_off_minutes {
            10 => 1,
            15 => 2,
            30 => 3,
            _ => 0,
        };
        st.settings_ctrls.push(make_combo(
            hwnd,
            h_inst,
            ID_CMB_IDLE,
            lx,
            413 + y_off,
            lw,
            st.font_body,
            &["Disabled", "10 minutes", "15 minutes", "30 minutes"],
            idle_idx,
        ));

        let l_trig = make_label(hwnd, h_inst, "Adaptive Trigger Force Cap:", lx, 446 + y_off, lw, 18, st.font_small);
        st.muted_labels.push(l_trig);
        st.settings_ctrls.push(l_trig);
        let trig_idx = match s.trigger_power_cap {
            0 => 0,
            1 => 1,
            2 => 2,
            3 => 3,
            _ => 4,
        };
        st.settings_ctrls.push(make_combo(
            hwnd,
            h_inst,
            ID_CMB_TRIGGER_CAP,
            lx,
            465 + y_off,
            lw,
            st.font_body,
            &[
                "100% Native Force",
                "87.5% Force",
                "75% Force",
                "62.5% Force",
                "50% Force (Light)",
            ],
            trig_idx,
        ));

        let l_lb = make_label(hwnd, h_inst, "Lightbar Mode:", lx, 498 + y_off, lw, 18, st.font_small);
        st.muted_labels.push(l_lb);
        st.settings_ctrls.push(l_lb);
        let lb_idx = match s.lightbar_mode {
            LightbarMode::GameNative => 0,
            LightbarMode::BatteryGradient => 1,
            LightbarMode::StaticRgb(0, 80, 255) => 2,
            LightbarMode::StaticRgb(0, 210, 255) => 3,
            LightbarMode::StaticRgb(255, 160, 0) => 4,
            LightbarMode::StaticRgb(0, 0, 0) => 5,
            LightbarMode::StaticRgb(_, _, _) => 2,
        };
        st.settings_ctrls.push(make_combo(
            hwnd,
            h_inst,
            ID_CMB_LIGHTBAR,
            lx,
            517 + y_off,
            lw,
            st.font_body,
            &[
                "Game Native (Dynamic RGB)",
                "Battery Level Indicator",
                "Static PlayStation Blue",
                "Static Cyan",
                "Static Amber",
                "Off",
            ],
            lb_idx,
        ));

        let l_led = make_label(hwnd, h_inst, "Player LED Brightness:", lx, 550 + y_off, lw, 18, st.font_small);
        st.muted_labels.push(l_led);
        st.settings_ctrls.push(l_led);
        st.settings_ctrls.push(make_combo(
            hwnd,
            h_inst,
            ID_CMB_LED_BRIGHT,
            lx,
            569 + y_off,
            lw,
            st.font_body,
            &["High", "Medium", "Low"],
            (s.led_brightness as usize).min(2),
        ));

        // Right Column: HD Haptics & Audio
        let rx = 330;
        let rw = 290;
        let sec_r = make_label(hwnd, h_inst, "HD Haptics & Controller Audio", rx, 180 + y_off, rw, 20, st.font_section);
        st.accent_labels.push(sec_r);
        st.settings_ctrls.push(sec_r);

        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_SPEAKER, "Controller Speaker & 3.5mm Audio (Opus)", rx, 206 + y_off, rw, st.font_body, s.speaker_enabled));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_MUTE_SILENT, "Auto-Mute Speaker Amp When Silent", rx, 232 + y_off, rw, st.font_body, s.mute_amp_when_silent));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_MIC_DUPLEX, "Bluetooth Mic Duplex (0xD4 -> USB Mic)", rx, 258 + y_off, rw, st.font_body, s.mic_duplex_enabled));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_DOUBLE_0X39, "Double-Frame 0x39 (21.3ms Smooth)", rx, 284 + y_off, rw, st.font_body, s.double_frame_0x39));
        st.settings_ctrls.push(make_checkbox(hwnd, h_inst, ID_CHK_FOOTSTEP_BOOST, "Micro-Haptics & Texture Detail Boost", rx, 310 + y_off, rw, st.font_body, s.footstep_boost));

        let gain_pct = (s.haptics_gain * 100.0).round() as i32;
        st.lbl_gain = make_label(
            hwnd,
            h_inst,
            &format!("HD Haptics Gain: {}%", gain_pct),
            rx,
            340 + y_off,
            rw,
            18,
            st.font_body,
        );
        st.settings_ctrls.push(st.lbl_gain);

        let tb_cls = wide("msctls_trackbar32");
        let empty = wide("");
        st.sld_haptics = CreateWindowExW(
            0,
            tb_cls.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | TBS_HORZ | TBS_AUTOTICKS,
            rx,
            358 + y_off,
            rw,
            28,
            hwnd,
            ID_SLD_HAPTICS as usize as Hmenu,
            h_inst,
            null_mut(),
        );
        SetWindowTheme(st.sld_haptics, empty.as_ptr(), empty.as_ptr());
        SendMessageW(st.sld_haptics, TBM_SETRANGEMIN, 0, 25);
        SendMessageW(st.sld_haptics, TBM_SETRANGEMAX, 0, 300);
        SendMessageW(st.sld_haptics, TBM_SETTICFREQ, 25, 0);
        SendMessageW(st.sld_haptics, TBM_SETPOS, 1, gain_pct.clamp(25, 300) as isize);
        st.settings_ctrls.push(st.sld_haptics);

        let l_buf = make_label(hwnd, h_inst, "Bluetooth Audio Buffer Length:", rx, 396 + y_off, rw, 18, st.font_small);
        st.muted_labels.push(l_buf);
        st.settings_ctrls.push(l_buf);
        let buf_idx = match s.bt_buffer_length {
            0..=33 => 0,
            34..=42 => 1,
            43..=54 => 2,
            55..=68 => 3,
            _ => 4,
        };
        st.settings_ctrls.push(make_combo(
            hwnd,
            h_inst,
            ID_CMB_BT_BUF,
            rx,
            415 + y_off,
            rw,
            st.font_body,
            &[
                "32 (Ultra-Low Latency)",
                "36 (Snappy — Recommended)",
                "48 (Balanced)",
                "64 (Stable)",
                "80 (High-Jitter BT)",
            ],
            buf_idx,
        ));

        let l_lat = make_label(hwnd, h_inst, "Max Haptic Queue Latency:", rx, 450 + y_off, rw, 18, st.font_small);
        st.muted_labels.push(l_lat);
        st.settings_ctrls.push(l_lat);
        let lat_idx = match s.max_haptic_latency_ms {
            0..=50 => 0,
            51..=70 => 1,
            71..=90 => 2,
            _ => 3,
        };
        st.settings_ctrls.push(make_combo(
            hwnd,
            h_inst,
            ID_CMB_MAX_LAT,
            rx,
            469 + y_off,
            rw,
            st.font_body,
            &["40 ms", "60 ms (Recommended)", "80 ms", "100 ms"],
            lat_idx,
        ));

        let tip = make_label(
            hwnd,
            h_inst,
            "Recommended Windows setup:\n\
             1. Disable Steam Input for native DualSense games.\n\
             2. Set DualSense Speakers to Quadraphonic\n\
                (100% mixer vol, Spatial Sound OFF).\n\
             3. Ensure HidHide shows Cloaked above.",
            rx,
            510 + y_off,
            rw,
            84,
            st.font_small,
        );
        st.muted_labels.push(tip);
        st.settings_ctrls.push(tip);

        // =========================================================================
        // TAB 1: Hardware Test (2D Live DualSense Image + Adaptive Triggers + Sound)
        // =========================================================================
        st.pad_canvas = create_pad_canvas(hwnd, h_inst, 20, 218, 600, 258);
        st.test_ctrls.push(st.pad_canvas);

        let t_trig_hdr = make_label(hwnd, h_inst, "Adaptive Triggers Test", 20, 486, 300, 20, st.font_section);
        st.accent_labels.push(t_trig_hdr);
        st.test_ctrls.push(t_trig_hdr);

        let t_l2_lbl = make_label(hwnd, h_inst, "L2:", 20, 514, 24, 20, st.font_body);
        st.test_ctrls.push(t_l2_lbl);
        let trigger_items = [
            "Off (Release)",
            "Soft Resistance",
            "Hard Wall",
            "Weapon Break",
            "Bow Tension Snap",
            "Machine Gun Vib",
            "Progressive Slope",
            "Galloping Pulse",
        ];
        st.test_ctrls.push(make_combo(
            hwnd,
            h_inst,
            ID_TEST_CMB_L2,
            46,
            510,
            162,
            st.font_body,
            &trigger_items,
            3, // Weapon Break default
        ));

        let t_r2_lbl = make_label(hwnd, h_inst, "R2:", 218, 514, 24, 20, st.font_body);
        st.test_ctrls.push(t_r2_lbl);
        st.test_ctrls.push(make_combo(
            hwnd,
            h_inst,
            ID_TEST_CMB_R2,
            244,
            510,
            162,
            st.font_body,
            &trigger_items,
            4, // Bow Tension Snap default
        ));

        st.test_ctrls.push(make_button(hwnd, h_inst, ID_TEST_BTN_APPLY_TRIG, "Apply Triggers", 418, 509, 112, 26, st.font_body));
        st.test_ctrls.push(make_button(hwnd, h_inst, ID_TEST_BTN_RESET_TRIG, "Release", 536, 509, 84, 26, st.font_body));

        let t_snd_hdr = make_label(hwnd, h_inst, "Sound & HD Haptics Test", 20, 550, 320, 20, st.font_section);
        st.accent_labels.push(t_snd_hdr);
        st.test_ctrls.push(t_snd_hdr);

        st.test_ctrls.push(make_button(hwnd, h_inst, ID_TEST_BTN_SPEAKER, "Speaker Chime", 20, 576, 145, 30, st.font_body));
        st.test_ctrls.push(make_button(hwnd, h_inst, ID_TEST_BTN_HAPTICS, "HD Haptics L/R", 171, 576, 145, 30, st.font_body));
        st.test_ctrls.push(make_button(hwnd, h_inst, ID_TEST_BTN_FOOTSTEP, "Tactile Footsteps", 322, 576, 145, 30, st.font_body));
        st.test_ctrls.push(make_button(hwnd, h_inst, ID_TEST_BTN_RUMBLE, "Classic Rumble", 473, 576, 147, 30, st.font_body));

        let t_note = make_label(
            hwnd,
            h_inst,
            "Speaker Chime tests real BT Opus audio (needs opus.dll next to .exe); HD Haptics, Triggers & Rumble work without it.",
            20,
            614,
            600,
            28,
            st.font_small,
        );
        st.muted_labels.push(t_note);
        st.test_ctrls.push(t_note);

        // Start on Settings tab (hide Hardware Test controls initially)
        for &c in &st.test_ctrls {
            ShowWindow(c, SW_HIDE);
        }

        // Action Bar (always visible)
        let by = 656;
        let bh = 30;
        make_button(hwnd, h_inst, ID_BTN_REATTACH, "Re-Attach USB", 20, by, 122, bh, st.font_body);
        make_button(hwnd, h_inst, ID_BTN_CLOAK, "Cloak BT", 150, by, 102, bh, st.font_body);
        make_button(hwnd, h_inst, ID_BTN_UNCLOAK, "Uncloak BT", 260, by, 102, bh, st.font_body);
        make_button(hwnd, h_inst, ID_BTN_POWEROFF, "Power Off Pad", 370, by, 130, bh, st.font_body);
        make_button(hwnd, h_inst, ID_BTN_QUIT, "Quit", 510, by, 110, bh, st.font_body);
    }

    unsafe fn switch_tab(hwnd: Hwnd, st: &mut UiState, tab: usize) {
        st.active_tab = tab;
        for &c in &st.settings_ctrls {
            ShowWindow(c, if tab == 0 { SW_SHOW } else { SW_HIDE });
        }
        for &c in &st.test_ctrls {
            ShowWindow(c, if tab == 1 { SW_SHOW } else { SW_HIDE });
        }
        if tab == 1 {
            let inp = st.mgr.live_input();
            let conn = st.mgr.snapshot().bt_connected;
            update_pad_canvas(st.pad_canvas, inp, conn);
            SetTimer(hwnd, TIMER_CANVAS_ID, 33, null());
        } else {
            KillTimer(hwnd, TIMER_CANVAS_ID);
        }
        InvalidateRect(hwnd, null(), 1);
    }

    unsafe fn refresh_live_status(st: &UiState) {
        let snap = st.mgr.snapshot();

        let bat_str = match snap.battery_percent {
            Some(p) if snap.charging => format!("{}% (Charging)", p),
            Some(p) => format!("{}%", p),
            None => "—".to_string(),
        };
        let audio_jack = if snap.headphones_plugged {
            "3.5mm Headphones"
        } else {
            "Built-in Speaker"
        };
        let ctrl_line = if snap.bt_connected {
            format!(
                "Controller: {}  [{}]  |  Battery: {}  |  {}",
                snap.product_name, snap.bt_mac, bat_str, audio_jack
            )
        } else if snap.wired_usb_detected {
            "Controller: Wired USB DualSense detected (Bridge stands by for Bluetooth)".to_string()
        } else {
            "Controller: Waiting for Bluetooth DualSense...".to_string()
        };

        let hap_str = if snap.haptics_active {
            format!("ON ({}%)", snap.haptics_peak_pct)
        } else {
            "Idle".to_string()
        };
        let usb_line = format!(
            "Virtual USB: {}  |  4ch Audio: {}  |  Haptics: {}  |  Speaker: {}",
            if snap.virtual_usb_attached {
                "Attached (Wired Mode)"
            } else {
                "Waiting for usbip-win2"
            },
            if snap.audio_streaming { "ACTIVE" } else { "Idle" },
            hap_str,
            if snap.speaker_active { "ON" } else { "Idle" }
        );

        let stats_line = format!(
            "In {}  |  Out {}  |  BT Aud {}  |  Max {:.1}ms  |  Trig L:{:#04X} R:{:#04X} Cap:{}",
            snap.input_reports,
            snap.output_reports,
            snap.bt_audio_packets,
            snap.max_write_ms,
            snap.last_game_l2_mode,
            snap.last_game_r2_mode,
            snap.last_game_trig_cap,
        );

        let hidhide_str = if snap.deps.hidhide_cli.is_none() {
            "Not Installed"
        } else if snap.bt_connected && snap.hidhide_cloaked {
            "Cloaked (OK)"
        } else if snap.bt_connected {
            "NOT CLOAKED (click Cloak BT!)"
        } else {
            "Installed"
        };
        let deps_line = format!(
            "Drivers: usbip {}  |  HidHide: {}  |  opus.dll {}",
            if snap.deps.usbip_exe.is_some() { "OK" } else { "MISSING" },
            hidhide_str,
            if snap.deps.opus_loaded { "Loaded" } else { "Missing" }
        );

        let status_line = format!("Status: {}", snap.last_status_message);

        SetWindowTextW(st.lbl_ctrl, wide(&ctrl_line).as_ptr());
        SetWindowTextW(st.lbl_usb, wide(&usb_line).as_ptr());
        SetWindowTextW(st.lbl_stats, wide(&stats_line).as_ptr());
        SetWindowTextW(st.lbl_deps, wide(&deps_line).as_ptr());
        SetWindowTextW(st.lbl_status, wide(&status_line).as_ptr());

        let missing_any = snap.deps.usbip_exe.is_none() || snap.deps.hidhide_cli.is_none();
        EnableWindow(st.btn_install_deps, if missing_any { 1 } else { 0 });
        SetWindowTextW(
            st.btn_install_deps,
            wide(if missing_any { "Install Drivers" } else { "Drivers OK" }).as_ptr(),
        );
    }

    fn spawn_driver_install(hwnd: Hwnd, mgr: Arc<BridgeManager>) {
        let hwnd_raw = hwnd as usize;
        std::thread::spawn(move || {
            let res = mgr.install_missing_drivers();
            let title = wide("DualSense Bridge — Driver Setup");
            match res {
                Ok(out) => {
                    let body = wide(&out.message);
                    let flags = MB_OK | if out.reboot_recommended { MB_ICONWARNING } else { MB_ICONINFORMATION };
                    unsafe {
                        MessageBoxW(hwnd_raw as Hwnd, body.as_ptr(), title.as_ptr(), flags);
                    }
                }
                Err(e) => {
                    let body = wide(&e);
                    unsafe {
                        MessageBoxW(hwnd_raw as Hwnd, body.as_ptr(), title.as_ptr(), MB_OK | MB_ICONWARNING);
                    }
                }
            }
        });
    }

    fn spawn_update_check(hwnd: Hwnd, mgr: Arc<BridgeManager>, silent_if_current: bool) {
        if UPDATE_BUSY
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            if !silent_if_current {
                mgr.push_log("Update check is already running...".into());
            }
            return;
        }
        let hwnd_raw = hwnd as usize;
        std::thread::spawn(move || {
            if !silent_if_current {
                mgr.push_log(format!("Checking GitHub for updates (current v{APP_VERSION})..."));
            }
            let title = wide("DualSense Bridge — GitHub Updater");
            match check_for_updates() {
                Ok(UpdateCheckOutcome::UpdateAvailable { current, release }) => {
                    mgr.push_log(format!(
                        "Update available: v{} (current v{})",
                        release.version, current
                    ));
                    let notes_preview: String = release
                        .notes
                        .lines()
                        .take(6)
                        .collect::<Vec<_>>()
                        .join("\n");
                    let action_line = if release.installer_url.is_some() {
                        "Download and run the in-place Windows updater now?"
                    } else {
                        "Open the GitHub release page to download it now?"
                    };
                    let msg = if notes_preview.trim().is_empty() {
                        format!(
                            "A new version of DualSense Bridge is available!\n\n\
                             Current version: v{current}\n\
                             Latest version:  v{}\n\n\
                             {action_line}",
                            release.version
                        )
                    } else {
                        format!(
                            "A new version of DualSense Bridge is available!\n\n\
                             Current version: v{current}\n\
                             Latest version:  v{}\n\n\
                             Release notes:\n{notes_preview}\n\n\
                             {action_line}",
                            release.version
                        )
                    };
                    let w_msg = wide(&msg);
                    let choice = unsafe {
                        MessageBoxW(
                            hwnd_raw as Hwnd,
                            w_msg.as_ptr(),
                            title.as_ptr(),
                            MB_YESNO | MB_ICONINFORMATION,
                        )
                    };
                    if choice == IDYES {
                        if release.installer_url.is_some() {
                            mgr.push_log(format!("Downloading DualSenseBridge v{}...", release.version));
                            let last_pct = std::sync::atomic::AtomicU64::new(0);
                            let mgr_prog = Arc::clone(&mgr);
                            let ver_lbl = release.version.clone();
                            match download_and_launch_installer(&release, move |dl, total| {
                                let step = if total > 0 { (dl * 20) / total } else { dl / (2 * 1024 * 1024) };
                                if step > last_pct.load(Ordering::Relaxed) {
                                    last_pct.store(step, Ordering::Relaxed);
                                    let dl_mb = dl as f64 / (1024.0 * 1024.0);
                                    if total > 0 {
                                        let tot_mb = total as f64 / (1024.0 * 1024.0);
                                        mgr_prog.push_log(format!(
                                            "Downloading v{ver_lbl}: {dl_mb:.1} / {tot_mb:.1} MB..."
                                        ));
                                    } else {
                                        mgr_prog.push_log(format!(
                                            "Downloading v{ver_lbl}: {dl_mb:.1} MB..."
                                        ));
                                    }
                                }
                            }) {
                                Ok(_) => {
                                    mgr.push_log(format!(
                                        "Updater v{} launched — closing app to apply update...",
                                        release.version
                                    ));
                                    unsafe {
                                        PostMessageW(hwnd_raw as Hwnd, WM_QUIT_FOR_UPDATE, 0, 0);
                                    }
                                }
                                Err(e) => {
                                    mgr.push_log(format!("Update failed: {e}"));
                                    let w_err = wide(&format!("Update download failed:\n{e}"));
                                    unsafe {
                                        MessageBoxW(
                                            hwnd_raw as Hwnd,
                                            w_err.as_ptr(),
                                            title.as_ptr(),
                                            MB_OK | MB_ICONWARNING,
                                        );
                                    }
                                }
                            }
                        } else {
                            open_url_in_browser(&release.html_url);
                        }
                    }
                }
                Ok(UpdateCheckOutcome::UpToDate { current, latest }) => {
                    mgr.push_log(format!("Up to date (v{current}, latest v{latest})"));
                    if !silent_if_current {
                        let w_msg = wide(&format!(
                            "You are running the latest version of DualSense Bridge (v{current})."
                        ));
                        unsafe {
                            MessageBoxW(
                                hwnd_raw as Hwnd,
                                w_msg.as_ptr(),
                                title.as_ptr(),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                    }
                }
                Ok(UpdateCheckOutcome::NoReleasesYet { current }) => {
                    mgr.push_log(format!("Running v{current} (no newer GitHub release yet)"));
                    if !silent_if_current {
                        let w_msg = wide(&format!(
                            "Running DualSense Bridge v{current}.\nNo newer GitHub release is published yet."
                        ));
                        unsafe {
                            MessageBoxW(
                                hwnd_raw as Hwnd,
                                w_msg.as_ptr(),
                                title.as_ptr(),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                    }
                }
                Err(e) => {
                    if !silent_if_current {
                        mgr.push_log(format!("Update check failed: {e}"));
                        let w_err = wide(&format!("Could not check GitHub for updates:\n{e}"));
                        unsafe {
                            MessageBoxW(
                                hwnd_raw as Hwnd,
                                w_err.as_ptr(),
                                title.as_ptr(),
                                MB_OK | MB_ICONWARNING,
                            );
                        }
                    }
                }
            }
            UPDATE_BUSY.store(false, Ordering::SeqCst);
        });
    }

    unsafe fn is_checked(hwnd: Hwnd, id: u16) -> bool {
        let ctrl = GetDlgItem(hwnd, id as i32);
        SendMessageW(ctrl, BM_GETCHECK, 0, 0) as usize == BST_CHECKED
    }

    unsafe fn combo_sel(hwnd: Hwnd, id: u16) -> isize {
        let ctrl = GetDlgItem(hwnd, id as i32);
        SendMessageW(ctrl, CB_GETCURSEL, 0, 0)
    }

    unsafe fn sync_controls_to_settings(hwnd: Hwnd, st: &mut UiState) {
        if st.updating {
            return;
        }
        let mut s = st.mgr.settings();
        let prev_start_win = s.start_with_windows;

        s.bridge_enabled = is_checked(hwnd, ID_CHK_ENABLE);
        s.auto_attach_usbip = is_checked(hwnd, ID_CHK_AUTO_ATTACH);
        s.synthetic_mac = is_checked(hwnd, ID_CHK_SYNTH_MAC);
        s.hidhide_cloak_bt = is_checked(hwnd, ID_CHK_HIDHIDE);
        s.keepalive_enabled = is_checked(hwnd, ID_CHK_KEEPALIVE);
        s.start_with_windows = is_checked(hwnd, ID_CHK_START_WIN);
        s.minimize_to_tray = is_checked(hwnd, ID_CHK_MIN_TRAY);
        s.speaker_enabled = is_checked(hwnd, ID_CHK_SPEAKER);
        s.mute_amp_when_silent = is_checked(hwnd, ID_CHK_MUTE_SILENT);
        s.mic_duplex_enabled = is_checked(hwnd, ID_CHK_MIC_DUPLEX);
        s.double_frame_0x39 = is_checked(hwnd, ID_CHK_DOUBLE_0X39);
        s.footstep_boost = is_checked(hwnd, ID_CHK_FOOTSTEP_BOOST);

        let pos = SendMessageW(st.sld_haptics, TBM_GETPOS, 0, 0).clamp(25, 300) as i32;
        s.haptics_gain = (pos as f32) / 100.0;
        SetWindowTextW(
            st.lbl_gain,
            wide(&format!("HD Haptics Gain: {}%", pos)).as_ptr(),
        );

        s.idle_power_off_minutes = match combo_sel(hwnd, ID_CMB_IDLE) {
            1 => 10,
            2 => 15,
            3 => 30,
            _ => 0,
        };
        s.trigger_power_cap = match combo_sel(hwnd, ID_CMB_TRIGGER_CAP) {
            1 => 1,
            2 => 2,
            3 => 3,
            4 => 4,
            _ => 0,
        };
        s.lightbar_mode = match combo_sel(hwnd, ID_CMB_LIGHTBAR) {
            1 => LightbarMode::BatteryGradient,
            2 => LightbarMode::StaticRgb(0, 80, 255),
            3 => LightbarMode::StaticRgb(0, 210, 255),
            4 => LightbarMode::StaticRgb(255, 160, 0),
            5 => LightbarMode::StaticRgb(0, 0, 0),
            _ => LightbarMode::GameNative,
        };
        s.led_brightness = match combo_sel(hwnd, ID_CMB_LED_BRIGHT) {
            1 => 1,
            2 => 2,
            _ => 0,
        };
        s.bt_buffer_length = match combo_sel(hwnd, ID_CMB_BT_BUF) {
            0 => 32,
            1 => 36,
            2 => 48,
            3 => 64,
            4 => 80,
            _ => 36,
        };
        s.max_haptic_latency_ms = match combo_sel(hwnd, ID_CMB_MAX_LAT) {
            0 => 40,
            2 => 80,
            3 => 100,
            _ => 60,
        };

        if s.start_with_windows != prev_start_win {
            let _ = set_start_with_windows(s.start_with_windows);
        }

        st.mgr.update_settings(s);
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
                // Dark titlebar on Windows 10/11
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
                    let mut rc = Rect {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    GetClientRect(hwnd, &mut rc);
                    FillRect(hdc, &rc, st.bg_brush);

                    let card = Rect {
                        left: 18,
                        top: 58,
                        right: rc.right - 18,
                        bottom: 168,
                    };
                    FillRect(hdc, &card, st.card_brush);

                    // Subtle divider + PlayStation-blue active underline below active tab
                    let tab_line = Rect {
                        left: 18,
                        top: 207,
                        right: rc.right - 18,
                        bottom: 208,
                    };
                    FillRect(hdc, &tab_line, st.card_brush);
                    let active_bar = if st.active_tab == 0 {
                        Rect { left: 20, top: 204, right: 156, bottom: 208 }
                    } else {
                        Rect { left: 162, top: 204, right: 310, bottom: 208 }
                    };
                    FillRect(hdc, &active_bar, st.accent_brush);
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
            WM_TIMER => {
                if let Some(st) = ptr.as_mut() {
                    if wparam == TIMER_REFRESH_ID {
                        if !st.tray_added {
                            st.tray_added = add_tray_icon(hwnd, st);
                        }
                        refresh_live_status(st);
                    } else if wparam == TIMER_CANVAS_ID && st.active_tab == 1 {
                        let inp = st.mgr.live_input();
                        let conn = st.mgr.snapshot().bt_connected;
                        update_pad_canvas(st.pad_canvas, inp, conn);
                    }
                }
                0
            }
            WM_HSCROLL => {
                if let Some(st) = ptr.as_mut() {
                    if (lparam as Hwnd) == st.sld_haptics {
                        sync_controls_to_settings(hwnd, st);
                    }
                }
                0
            }
            WM_COMMAND => {
                let id = (wparam & 0xFFFF) as u16;
                let code = ((wparam >> 16) & 0xFFFF) as u16;
                if let Some(st) = ptr.as_mut() {
                    match id {
                        ID_CHK_ENABLE..=ID_CHK_FOOTSTEP_BOOST if code == BN_CLICKED => {
                            sync_controls_to_settings(hwnd, st);
                        }
                        ID_CMB_IDLE..=ID_CMB_MAX_LAT if code == CBN_SELCHANGE => {
                            sync_controls_to_settings(hwnd, st);
                        }
                        ID_TAB_SETTINGS => {
                            switch_tab(hwnd, st, 0);
                        }
                        ID_TAB_TEST => {
                            switch_tab(hwnd, st, 1);
                        }
                        ID_TEST_BTN_APPLY_TRIG => {
                            let l2 = TriggerPreset::from_index(combo_sel(hwnd, ID_TEST_CMB_L2).max(0) as usize);
                            let r2 = TriggerPreset::from_index(combo_sel(hwnd, ID_TEST_CMB_R2).max(0) as usize);
                            let mgr = Arc::clone(&st.mgr);
                            std::thread::spawn(move || {
                                let _ = mgr.test_apply_triggers(l2, r2);
                            });
                        }
                        ID_TEST_BTN_RESET_TRIG => {
                            let mgr = Arc::clone(&st.mgr);
                            std::thread::spawn(move || {
                                let _ = mgr.test_apply_triggers(TriggerPreset::Off, TriggerPreset::Off);
                            });
                        }
                        ID_TEST_BTN_SPEAKER => {
                            let _ = st.mgr.test_play_sound(TestSoundKind::SpeakerChime);
                        }
                        ID_TEST_BTN_HAPTICS => {
                            let _ = st.mgr.test_play_sound(TestSoundKind::HapticsSweep);
                        }
                        ID_TEST_BTN_FOOTSTEP => {
                            let _ = st.mgr.test_play_sound(TestSoundKind::FootstepRain);
                        }
                        ID_TEST_BTN_RUMBLE => {
                            let _ = st.mgr.test_play_sound(TestSoundKind::ClassicRumble);
                        }
                        ID_BTN_INSTALL_DEPS | ID_TRAY_INSTALL_DEPS => {
                            spawn_driver_install(hwnd, Arc::clone(&st.mgr));
                        }
                        ID_BTN_CHECK_UPDATE | ID_TRAY_CHECK_UPDATE => {
                            spawn_update_check(hwnd, Arc::clone(&st.mgr), false);
                        }
                        ID_BTN_REATTACH | ID_TRAY_REATTACH => {
                            let mgr = Arc::clone(&st.mgr);
                            std::thread::spawn(move || {
                                let _ = mgr.reattach_usbip();
                            });
                        }
                        ID_BTN_CLOAK => {
                            let mgr = Arc::clone(&st.mgr);
                            std::thread::spawn(move || {
                                if mgr.apply_hidhide_cloak().is_err() {
                                    let _ = mgr.cloak_bt_elevated();
                                }
                            });
                        }
                        ID_BTN_UNCLOAK => {
                            let mgr = Arc::clone(&st.mgr);
                            std::thread::spawn(move || {
                                let _ = mgr.uncloak_hidhide();
                            });
                        }
                        ID_BTN_POWEROFF | ID_TRAY_POWEROFF => {
                            let mgr = Arc::clone(&st.mgr);
                            std::thread::spawn(move || {
                                let _ = mgr.power_off_controller();
                            });
                        }
                        ID_TRAY_OPEN => {
                            restore_and_focus_window(hwnd, Some(st));
                        }
                        ID_BTN_QUIT | ID_TRAY_QUIT => {
                            DestroyWindow(hwnd);
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_SHOW_EXISTING => {
                restore_and_focus_window(hwnd, ptr.as_ref());
                0
            }
            WM_QUIT_FOR_UPDATE => {
                DestroyWindow(hwnd);
                0
            }
            WM_TRAYICON => {
                let ev = (lparam & 0xFFFF) as u32;
                match ev {
                    WM_LBUTTONDBLCLK | WM_LBUTTONUP | NIN_SELECT => {
                        restore_and_focus_window(hwnd, ptr.as_ref());
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        show_tray_menu(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                if let Some(st) = ptr.as_mut() {
                    if !st.tray_added {
                        st.tray_added = add_tray_icon(hwnd, st);
                    }
                    if st.tray_added && st.mgr.settings().minimize_to_tray {
                        KillTimer(hwnd, TIMER_CANVAS_ID);
                        ShowWindow(hwnd, SW_HIDE);
                        if !st.tray_balloon_shown {
                            st.tray_balloon_shown = true;
                            show_tray_minimized_balloon(hwnd);
                        }
                        return 0;
                    }
                }
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_REFRESH_ID);
                KillTimer(hwnd, TIMER_CANVAS_ID);
                if let Some(st) = ptr.as_mut() {
                    if st.tray_added {
                        remove_tray_icon(hwnd);
                        st.tray_added = false;
                    }
                }
                let _ = GetDlgCtrlID(hwnd); // keep helper linked cleanly
                PostQuitMessage(0);
                0
            }
            _ => {
                if let Some(st) = ptr.as_mut() {
                    if st.wm_taskbar_created != 0 && msg == st.wm_taskbar_created {
                        st.tray_added = add_tray_icon(hwnd, st);
                        return 0;
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
    }

    pub fn focus_existing_window() {
        unsafe {
            let class_name = wide("DualSenseBridgeWinSettingsWnd");
            let existing = FindWindowW(class_name.as_ptr(), null());
            if !existing.is_null() {
                PostMessageW(existing, WM_SHOW_EXISTING, 0, 0);
            }
        }
    }

    pub fn run_settings_gui(mgr: Arc<BridgeManager>, start_minimized: bool) {
        unsafe {
            let icc = InitCommonControlsEx {
                dw_size: size_of::<InitCommonControlsEx>() as u32,
                dw_icc: ICC_STANDARD_CLASSES | ICC_BAR_CLASSES,
            };
            InitCommonControlsEx(&icc);

            let h_inst = GetModuleHandleW(null());
            let class_name = wide("DualSenseBridgeWinSettingsWnd");
            let title = wide(&format!("DualSense Bridge v{APP_VERSION} — Windows Settings"));

            let state = Box::new(UiState::new(mgr, h_inst));
            let bg_brush = state.bg_brush;

            let app_icon = load_app_icon(h_inst);
            let (small_icon, small_owned) = load_small_icon(h_inst);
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
                h_icon_sm: small_icon,
            };
            RegisterClassExW(&wc);

            let win_w = 656;
            let win_h = 742;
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
                if small_owned && !small_icon.is_null() {
                    DestroyIcon(small_icon);
                }
                return;
            }

            let state_ptr = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

            {
                let st = &mut *state_ptr;
                st.tray_icon = small_icon;
                st.tray_icon_owned = small_owned;

                // Allow Explorer & non-elevated second instances to deliver tray clicks and restore messages
                // even if DualSenseBridge was ever launched elevated (UIPI bypass for our own tray/restore msgs).
                let _ = ChangeWindowMessageFilterEx(hwnd, WM_TRAYICON, MSGFLT_ALLOW, null_mut());
                let _ = ChangeWindowMessageFilterEx(hwnd, WM_SHOW_EXISTING, MSGFLT_ALLOW, null_mut());
                if st.wm_taskbar_created != 0 {
                    let _ = ChangeWindowMessageFilterEx(
                        hwnd,
                        st.wm_taskbar_created,
                        MSGFLT_ALLOW,
                        null_mut(),
                    );
                }

                st.updating = true;
                populate_controls(hwnd, st);
                st.updating = false;
                st.tray_added = add_tray_icon(hwnd, st);
                refresh_live_status(st);
            }

            SetTimer(hwnd, TIMER_REFRESH_ID, 500, null());

            // Silent background update check on launch (only prompts if a newer GitHub release exists)
            {
                let st = &*state_ptr;
                if st.mgr.settings().auto_check_updates {
                    let mgr_upd = Arc::clone(&st.mgr);
                    let hwnd_raw = hwnd as usize;
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs(3));
                        spawn_update_check(hwnd_raw as Hwnd, mgr_upd, true);
                    });
                }
            }

            if !start_minimized {
                ShowWindow(hwnd, SW_SHOW);
                UpdateWindow(hwnd);

                // First-run convenience: offer one-click auto-install if usbip-win2 or HidHide is missing
                let st = &*state_ptr;
                let deps = st.mgr.snapshot().deps;
                let mut missing = Vec::new();
                if deps.usbip_exe.is_none() {
                    missing.push("usbip-win2 (required for Virtual USB DualSense)");
                }
                if deps.hidhide_cli.is_none() {
                    missing.push("HidHide (recommended so games & Steam see only 1 controller)");
                }
                if !missing.is_empty() {
                    let prompt = format!(
                        "Missing Windows driver(s):\n  • {}\n\n\
                         Download and install them automatically now?\n\
                         (Requires Administrator UAC approval; a reboot may be required afterward.)",
                        missing.join("\n  • ")
                    );
                    let w_prompt = wide(&prompt);
                    let w_cap = wide("DualSense Bridge — Auto-Install Drivers");
                    if MessageBoxW(
                        hwnd,
                        w_prompt.as_ptr(),
                        w_cap.as_ptr(),
                        MB_YESNO | MB_ICONQUESTION,
                    ) == IDYES
                    {
                        spawn_driver_install(hwnd, Arc::clone(&st.mgr));
                    }
                }
            }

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

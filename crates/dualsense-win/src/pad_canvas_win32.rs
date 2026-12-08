//! Flicker-free double-buffered Win32 GDI+ (`gdiplus.dll`) 2D DualSense controller diagram.
//!
//! Renders the authentic MIT-licensed `dualshock-tools` DualSense SVG vector with full
//! anti-aliasing (`SmoothingModeHighQuality`), DPI-scaled HUD telemetry, live button
//! illumination, curved analog L2/R2 fill meters + adaptive-force badges, live 2D stick
//! deflection inside recessed wells, L3/R3 click rings, hardware mic-mute indicator,
//! and 2-finger capacitive touchpad tracking.

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::{c_void, OsStr};
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Once;

    use dualsense_core::reports::DualSenseInput;

    use crate::bridge::format_pressed_buttons;
    use crate::i18n::{strings, Lang};
    use crate::pad_vector_data as vec_data;
    use crate::pad_vector_data::VecCmd;

    pub type Hwnd = *mut c_void;
    pub type Hinstance = *mut c_void;
    type Hdc = *mut c_void;
    type Hbrush = *mut c_void;
    type Hpen = *mut c_void;
    type Hbitmap = *mut c_void;
    type Hfont = *mut c_void;
    type Hgdiobj = *mut c_void;
    type Wparam = usize;
    type Lparam = isize;
    type Lresult = isize;

    type GpGraphics = *mut c_void;
    type GpPath = *mut c_void;
    type GpBrush = *mut c_void;
    type GpPen = *mut c_void;

    const WS_CHILD: u32 = 0x4000_0000;
    const WM_PAINT: u32 = 0x000F;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_DESTROY: u32 = 0x0002;
    const GWLP_USERDATA: i32 = -21;
    const CS_HREDRAW: u32 = 0x0002;
    const CS_VREDRAW: u32 = 0x0001;
    const PS_SOLID: i32 = 0;
    const SRCCOPY: u32 = 0x00CC_0020;
    const TRANSPARENT: i32 = 1;
    const DT_LEFT: u32 = 0x0000;
    const DT_RIGHT: u32 = 0x0002;
    const DT_VCENTER: u32 = 0x0004;
    const DT_SINGLELINE: u32 = 0x0020;
    const DT_END_ELLIPSIS: u32 = 0x8000;
    const FW_NORMAL: i32 = 400;
    const FW_BOLD: i32 = 700;
    const DEFAULT_CHARSET: u32 = 1;
    const CLEARTYPE_QUALITY: u32 = 5;
    const DEFAULT_PITCH: u32 = 0;
    const IDC_ARROW: usize = 32512;

    const FILL_MODE_ALTERNATE: i32 = 0;
    const SMOOTHING_MODE_HIGH_QUALITY: i32 = 2;
    const PIXEL_OFFSET_MODE_HIGH_QUALITY: i32 = 2;
    const COMBINE_MODE_REPLACE: i32 = 0;
    const MATRIX_ORDER_PREPEND: i32 = 0;
    const UNIT_WORLD: i32 = 0;
    const LINE_CAP_ROUND: i32 = 2;
    const LINE_JOIN_ROUND: i32 = 2;

    const fn gdi_rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
        ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
    }

    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        argb(255, r, g, b)
    }

    const GDI_PARENT_BG: u32 = gdi_rgb(24, 27, 33);
    const GDI_CANVAS_BG: u32 = gdi_rgb(20, 23, 30);
    const GDI_BORDER: u32 = gdi_rgb(52, 60, 74);
    const GDI_DIVIDER: u32 = gdi_rgb(39, 46, 59);
    const GDI_TEXT_LIGHT: u32 = gdi_rgb(228, 235, 245);
    const GDI_TEXT_MUTED: u32 = gdi_rgb(142, 162, 190);
    const GDI_TEXT_ACCENT: u32 = gdi_rgb(56, 160, 255);
    const GDI_TEXT_FORCE: u32 = gdi_rgb(255, 164, 52);

    const COL_BODY_BASE: u32 = rgb(32, 37, 48);
    const COL_SHELL_WHITE: u32 = rgb(230, 235, 243);
    const COL_CHIN_DARK: u32 = rgb(34, 39, 50);
    const COL_BODY_CONTOUR: u32 = rgb(88, 99, 119);

    const COL_TRIGGER_IDLE: u32 = rgb(39, 45, 56);
    const COL_TRIGGER_OUTLINE: u32 = rgb(93, 104, 125);
    const COL_BUMPER_IDLE: u32 = rgb(43, 50, 64);
    const COL_BUMPER_OUTLINE: u32 = rgb(107, 119, 142);

    const COL_TP_IDLE: u32 = rgb(207, 214, 227);
    const COL_TP_LIGHTBAR: u32 = rgb(47, 140, 255);
    const COL_TP_CLICK: u32 = rgb(56, 160, 255);
    const COL_TP_CLICK_OUTLINE: u32 = rgb(144, 212, 255);

    const COL_BTN_LIGHT_IDLE: u32 = rgb(212, 219, 230);
    const COL_BTN_LIGHT_OUTLINE: u32 = rgb(112, 124, 146);
    const COL_BTN_DARK_IDLE: u32 = rgb(47, 54, 69);
    const COL_BTN_DARK_OUTLINE: u32 = rgb(122, 135, 158);

    const COL_ACTIVE: u32 = rgb(56, 160, 255);
    const COL_ACTIVE_OUTLINE: u32 = rgb(140, 212, 255);
    const COL_FORCE_AMBER: u32 = rgb(255, 157, 46);
    const COL_FORCE_OUTLINE: u32 = rgb(255, 206, 128);
    const COL_MUTE_HW: u32 = rgb(217, 130, 43);
    const COL_MUTE_PRESS: u32 = rgb(255, 175, 55);

    const COL_WELL_BG: u32 = rgb(20, 24, 33);
    const COL_WELL_RING: u32 = rgb(74, 84, 104);
    const COL_WELL_GUIDE: u32 = rgb(42, 49, 64);
    const COL_STICK_IDLE: u32 = rgb(46, 52, 66);
    const COL_STICK_MOVED: u32 = rgb(59, 91, 133);
    const COL_STICK_OUTLINE_IDLE: u32 = rgb(110, 122, 144);

    const COL_SPEAKER_DOT: u32 = rgb(94, 106, 128);
    const COL_TOUCH_DOT1: u32 = rgb(60, 230, 255);
    const COL_TOUCH_DOT2: u32 = rgb(255, 180, 60);
    const COL_WHITE: u32 = rgb(255, 255, 255);

    const COL_TRIANGLE: u32 = rgb(56, 207, 160);
    const COL_CIRCLE: u32 = rgb(245, 101, 101);
    const COL_CROSS: u32 = rgb(79, 155, 255);
    const COL_SQUARE: u32 = rgb(222, 120, 206);

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct PointF {
        x: f32,
        y: f32,
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: Hdc,
        f_erase: i32,
        rc_paint: Rect,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        hbr_background: Hbrush,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: *mut c_void,
    }

    #[repr(C)]
    struct GdiplusStartupInput {
        gdiplus_version: u32,
        debug_event_callback: *const c_void,
        suppress_background_thread: i32,
        suppress_external_codecs: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn LoadCursorW(hinst: Hinstance, name: *const u16) -> *mut c_void;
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
            hMenu: *mut c_void,
            hInstance: Hinstance,
            lpParam: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
        fn BeginPaint(hwnd: Hwnd, lpPaint: *mut PaintStruct) -> Hdc;
        fn EndPaint(hwnd: Hwnd, lpPaint: *const PaintStruct) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn FillRect(hdc: Hdc, lprc: *const Rect, hbr: Hbrush) -> i32;
        fn DrawTextW(
            hdc: Hdc,
            lpchText: *const u16,
            cchText: i32,
            lprc: *mut Rect,
            format: u32,
        ) -> i32;
        fn InvalidateRect(hwnd: Hwnd, lpRect: *const Rect, bErase: i32) -> i32;
        fn SetWindowLongPtrW(hwnd: Hwnd, nIndex: i32, dwNewLong: isize) -> isize;
        fn GetWindowLongPtrW(hwnd: Hwnd, nIndex: i32) -> isize;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
        fn DeleteDC(hdc: Hdc) -> i32;
        fn CreateCompatibleBitmap(hdc: Hdc, cx: i32, cy: i32) -> Hbitmap;
        fn SelectObject(hdc: Hdc, h: Hgdiobj) -> Hgdiobj;
        fn DeleteObject(ho: Hgdiobj) -> i32;
        fn BitBlt(
            hdc: Hdc,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            hdcSrc: Hdc,
            x1: i32,
            y1: i32,
            rop: u32,
        ) -> i32;
        fn CreateSolidBrush(color: u32) -> Hbrush;
        fn CreatePen(iStyle: i32, cWidth: i32, color: u32) -> Hpen;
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
        fn SetTextColor(hdc: Hdc, color: u32) -> u32;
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

    #[link(name = "gdiplus")]
    extern "system" {
        fn GdiplusStartup(
            token: *mut usize,
            input: *const GdiplusStartupInput,
            output: *mut c_void,
        ) -> i32;
        fn GdiplusShutdown(token: usize);
        fn GdipCreateFromHDC(hdc: Hdc, graphics: *mut GpGraphics) -> i32;
        fn GdipDeleteGraphics(graphics: GpGraphics) -> i32;
        fn GdipSetSmoothingMode(graphics: GpGraphics, mode: i32) -> i32;
        fn GdipSetPixelOffsetMode(graphics: GpGraphics, mode: i32) -> i32;
        fn GdipTranslateWorldTransform(
            graphics: GpGraphics,
            dx: f32,
            dy: f32,
            order: i32,
        ) -> i32;
        fn GdipScaleWorldTransform(graphics: GpGraphics, sx: f32, sy: f32, order: i32) -> i32;
        fn GdipSaveGraphics(graphics: GpGraphics, state: *mut u32) -> i32;
        fn GdipRestoreGraphics(graphics: GpGraphics, state: u32) -> i32;
        fn GdipSetClipPath(graphics: GpGraphics, path: GpPath, combine_mode: i32) -> i32;
        fn GdipResetClip(graphics: GpGraphics) -> i32;
        fn GdipCreatePath(fill_mode: i32, path: *mut GpPath) -> i32;
        fn GdipDeletePath(path: GpPath) -> i32;
        fn GdipStartPathFigure(path: GpPath) -> i32;
        fn GdipClosePathFigure(path: GpPath) -> i32;
        fn GdipAddPathLine(path: GpPath, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
        fn GdipAddPathBezier(
            path: GpPath,
            x1: f32,
            y1: f32,
            x2: f32,
            y2: f32,
            x3: f32,
            y3: f32,
            x4: f32,
            y4: f32,
        ) -> i32;
        fn GdipCreateSolidFill(color: u32, brush: *mut GpBrush) -> i32;
        fn GdipDeleteBrush(brush: GpBrush) -> i32;
        fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut GpPen) -> i32;
        fn GdipDeletePen(pen: GpPen) -> i32;
        fn GdipSetPenStartCap(pen: GpPen, cap: i32) -> i32;
        fn GdipSetPenEndCap(pen: GpPen, cap: i32) -> i32;
        fn GdipSetPenLineJoin(pen: GpPen, join: i32) -> i32;
        fn GdipFillPath(graphics: GpGraphics, brush: GpBrush, path: GpPath) -> i32;
        fn GdipFillRectangle(
            graphics: GpGraphics,
            brush: GpBrush,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
        ) -> i32;
        fn GdipFillEllipse(
            graphics: GpGraphics,
            brush: GpBrush,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
        ) -> i32;
        fn GdipDrawEllipse(
            graphics: GpGraphics,
            pen: GpPen,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
        ) -> i32;
        fn GdipDrawRectangle(
            graphics: GpGraphics,
            pen: GpPen,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
        ) -> i32;
        fn GdipDrawLine(
            graphics: GpGraphics,
            pen: GpPen,
            x1: f32,
            y1: f32,
            x2: f32,
            y2: f32,
        ) -> i32;
        fn GdipDrawPolygon(
            graphics: GpGraphics,
            pen: GpPen,
            points: *const PointF,
            count: i32,
        ) -> i32;
    }

    static GDIPLUS_INIT: Once = Once::new();
    static GDIPLUS_TOKEN: AtomicUsize = AtomicUsize::new(0);

    fn ensure_gdiplus_started() -> bool {
        GDIPLUS_INIT.call_once(|| {
            let mut token: usize = 0;
            let input = GdiplusStartupInput {
                gdiplus_version: 1,
                debug_event_callback: null(),
                suppress_background_thread: 0,
                suppress_external_codecs: 0,
            };
            unsafe {
                if GdiplusStartup(&mut token, &input, null_mut()) == 0 {
                    GDIPLUS_TOKEN.store(token, Ordering::SeqCst);
                }
            }
        });
        GDIPLUS_TOKEN.load(Ordering::SeqCst) != 0
    }

    /// Shuts down GDI+ cleanly after all canvas windows have been destroyed.
    pub fn shutdown_gdiplus() {
        let tok = GDIPLUS_TOKEN.swap(0, Ordering::SeqCst);
        if tok != 0 {
            unsafe {
                GdiplusShutdown(tok);
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    #[inline]
    fn scale_px(v: i32, dpi: u32) -> i32 {
        ((v as i64 * dpi as i64) + 48) as i32 / 96
    }

    unsafe fn build_path(cmds: &[VecCmd]) -> GpPath {
        let mut path: GpPath = null_mut();
        if GdipCreatePath(FILL_MODE_ALTERNATE, &mut path) != 0 || path.is_null() {
            return null_mut();
        }
        let mut cx = 0.0f32;
        let mut cy = 0.0f32;
        let mut sx = 0.0f32;
        let mut sy = 0.0f32;
        for &cmd in cmds {
            match cmd {
                VecCmd::M(x, y) => {
                    GdipStartPathFigure(path);
                    cx = x;
                    cy = y;
                    sx = x;
                    sy = y;
                }
                VecCmd::L(x, y) => {
                    GdipAddPathLine(path, cx, cy, x, y);
                    cx = x;
                    cy = y;
                }
                VecCmd::C(x1, y1, x2, y2, x, y) => {
                    GdipAddPathBezier(path, cx, cy, x1, y1, x2, y2, x, y);
                    cx = x;
                    cy = y;
                }
                VecCmd::Z => {
                    GdipClosePathFigure(path);
                    cx = sx;
                    cy = sy;
                }
            }
        }
        path
    }

    unsafe fn delete_path(p: GpPath) {
        if !p.is_null() {
            GdipDeletePath(p);
        }
    }

    struct PadPaths {
        body_outer: GpPath,
        body_left_shell: GpPath,
        body_center_chin: GpPath,
        body_right_shell: GpPath,
        body_contour: GpPath,
        l3_well: GpPath,
        l3_surround: GpPath,
        r3_well: GpPath,
        r3_surround: GpPath,
        trackpad_infill: GpPath,
        trackpad_outline: GpPath,
        l1_infill: GpPath,
        l1_outline: GpPath,
        r1_infill: GpPath,
        r1_outline: GpPath,
        l2_infill: GpPath,
        l2_outline: GpPath,
        r2_infill: GpPath,
        r2_outline: GpPath,
        up_infill: GpPath,
        up_outline: GpPath,
        down_infill: GpPath,
        down_outline: GpPath,
        left_infill: GpPath,
        left_outline: GpPath,
        right_infill: GpPath,
        right_outline: GpPath,
        triangle_infill: GpPath,
        triangle_outline: GpPath,
        circle_infill: GpPath,
        circle_outline: GpPath,
        cross_infill: GpPath,
        cross_outline: GpPath,
        square_infill: GpPath,
        square_outline: GpPath,
        create_infill: GpPath,
        create_outline: GpPath,
        options_infill: GpPath,
        options_outline: GpPath,
        ps_infill: GpPath,
        ps_outline: GpPath,
        mute_infill: GpPath,
        mute_outline: GpPath,
        l3_infill: GpPath,
        l3_outline: GpPath,
        r3_infill: GpPath,
        r3_outline: GpPath,
    }

    impl PadPaths {
        unsafe fn new() -> Self {
            Self {
                body_outer: build_path(vec_data::BODY_OUTER),
                body_left_shell: build_path(vec_data::BODY_LEFT_SHELL),
                body_center_chin: build_path(vec_data::BODY_CENTER_CHIN),
                body_right_shell: build_path(vec_data::BODY_RIGHT_SHELL),
                body_contour: build_path(vec_data::BODY_CONTOUR),
                l3_well: build_path(vec_data::L3_WELL),
                l3_surround: build_path(vec_data::L3_SURROUND),
                r3_well: build_path(vec_data::R3_WELL),
                r3_surround: build_path(vec_data::R3_SURROUND),
                trackpad_infill: build_path(vec_data::TRACKPAD_INFILL),
                trackpad_outline: build_path(vec_data::TRACKPAD_OUTLINE),
                l1_infill: build_path(vec_data::L1_INFILL),
                l1_outline: build_path(vec_data::L1_OUTLINE),
                r1_infill: build_path(vec_data::R1_INFILL),
                r1_outline: build_path(vec_data::R1_OUTLINE),
                l2_infill: build_path(vec_data::L2_INFILL),
                l2_outline: build_path(vec_data::L2_OUTLINE),
                r2_infill: build_path(vec_data::R2_INFILL),
                r2_outline: build_path(vec_data::R2_OUTLINE),
                up_infill: build_path(vec_data::UP_INFILL),
                up_outline: build_path(vec_data::UP_OUTLINE),
                down_infill: build_path(vec_data::DOWN_INFILL),
                down_outline: build_path(vec_data::DOWN_OUTLINE),
                left_infill: build_path(vec_data::LEFT_INFILL),
                left_outline: build_path(vec_data::LEFT_OUTLINE),
                right_infill: build_path(vec_data::RIGHT_INFILL),
                right_outline: build_path(vec_data::RIGHT_OUTLINE),
                triangle_infill: build_path(vec_data::TRIANGLE_INFILL),
                triangle_outline: build_path(vec_data::TRIANGLE_OUTLINE),
                circle_infill: build_path(vec_data::CIRCLE_INFILL),
                circle_outline: build_path(vec_data::CIRCLE_OUTLINE),
                cross_infill: build_path(vec_data::CROSS_INFILL),
                cross_outline: build_path(vec_data::CROSS_OUTLINE),
                square_infill: build_path(vec_data::SQUARE_INFILL),
                square_outline: build_path(vec_data::SQUARE_OUTLINE),
                create_infill: build_path(vec_data::CREATE_INFILL),
                create_outline: build_path(vec_data::CREATE_OUTLINE),
                options_infill: build_path(vec_data::OPTIONS_INFILL),
                options_outline: build_path(vec_data::OPTIONS_OUTLINE),
                ps_infill: build_path(vec_data::PS_INFILL),
                ps_outline: build_path(vec_data::PS_OUTLINE),
                mute_infill: build_path(vec_data::MUTE_INFILL),
                mute_outline: build_path(vec_data::MUTE_OUTLINE),
                l3_infill: build_path(vec_data::L3_INFILL),
                l3_outline: build_path(vec_data::L3_OUTLINE),
                r3_infill: build_path(vec_data::R3_INFILL),
                r3_outline: build_path(vec_data::R3_OUTLINE),
            }
        }
    }

    impl Drop for PadPaths {
        fn drop(&mut self) {
            unsafe {
                delete_path(self.body_outer);
                delete_path(self.body_left_shell);
                delete_path(self.body_center_chin);
                delete_path(self.body_right_shell);
                delete_path(self.body_contour);
                delete_path(self.l3_well);
                delete_path(self.l3_surround);
                delete_path(self.r3_well);
                delete_path(self.r3_surround);
                delete_path(self.trackpad_infill);
                delete_path(self.trackpad_outline);
                delete_path(self.l1_infill);
                delete_path(self.l1_outline);
                delete_path(self.r1_infill);
                delete_path(self.r1_outline);
                delete_path(self.l2_infill);
                delete_path(self.l2_outline);
                delete_path(self.r2_infill);
                delete_path(self.r2_outline);
                delete_path(self.up_infill);
                delete_path(self.up_outline);
                delete_path(self.down_infill);
                delete_path(self.down_outline);
                delete_path(self.left_infill);
                delete_path(self.left_outline);
                delete_path(self.right_infill);
                delete_path(self.right_outline);
                delete_path(self.triangle_infill);
                delete_path(self.triangle_outline);
                delete_path(self.circle_infill);
                delete_path(self.circle_outline);
                delete_path(self.cross_infill);
                delete_path(self.cross_outline);
                delete_path(self.square_infill);
                delete_path(self.square_outline);
                delete_path(self.create_infill);
                delete_path(self.create_outline);
                delete_path(self.options_infill);
                delete_path(self.options_outline);
                delete_path(self.ps_infill);
                delete_path(self.ps_outline);
                delete_path(self.mute_infill);
                delete_path(self.mute_outline);
                delete_path(self.l3_infill);
                delete_path(self.l3_outline);
                delete_path(self.r3_infill);
                delete_path(self.r3_outline);
            }
        }
    }

    struct CanvasState {
        input: DualSenseInput,
        connected: bool,
        lang: Lang,
        dpi: u32,
        has_drawn: bool,
        font_label: Hfont,
        font_value: Hfont,
        font_big: Hfont,
        paths: PadPaths,
    }

    impl CanvasState {
        fn make_fonts(dpi: u32) -> (Hfont, Hfont, Hfont) {
            unsafe {
                let face = wide("Segoe UI");
                let f_lbl = CreateFontW(
                    -scale_px(11, dpi),
                    0,
                    0,
                    0,
                    FW_BOLD,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    0,
                    0,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH,
                    face.as_ptr(),
                );
                let f_val = CreateFontW(
                    -scale_px(12, dpi),
                    0,
                    0,
                    0,
                    FW_NORMAL,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    0,
                    0,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH,
                    face.as_ptr(),
                );
                let f_big = CreateFontW(
                    -scale_px(17, dpi),
                    0,
                    0,
                    0,
                    FW_BOLD,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    0,
                    0,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH,
                    face.as_ptr(),
                );
                (f_lbl, f_val, f_big)
            }
        }

        fn new(dpi: u32, lang: Lang) -> Self {
            let _ = ensure_gdiplus_started();
            let (font_label, font_value, font_big) = Self::make_fonts(dpi);
            Self {
                input: DualSenseInput::default(),
                connected: false,
                lang,
                dpi,
                has_drawn: false,
                font_label,
                font_value,
                font_big,
                paths: unsafe { PadPaths::new() },
            }
        }

        fn set_dpi(&mut self, dpi: u32) {
            if self.dpi == dpi || dpi == 0 {
                return;
            }
            self.dpi = dpi;
            self.has_drawn = false;
            let (fl, fv, fb) = Self::make_fonts(dpi);
            let old_l = std::mem::replace(&mut self.font_label, fl);
            let old_v = std::mem::replace(&mut self.font_value, fv);
            let old_b = std::mem::replace(&mut self.font_big, fb);
            unsafe {
                DeleteObject(old_l);
                DeleteObject(old_v);
                DeleteObject(old_b);
            }
        }
    }

    impl Drop for CanvasState {
        fn drop(&mut self) {
            unsafe {
                DeleteObject(self.font_label);
                DeleteObject(self.font_value);
                DeleteObject(self.font_big);
            }
        }
    }

    unsafe fn fill_path_color(g: GpGraphics, path: GpPath, color: u32) {
        if path.is_null() {
            return;
        }
        let mut br: GpBrush = null_mut();
        if GdipCreateSolidFill(color, &mut br) == 0 && !br.is_null() {
            GdipFillPath(g, br, path);
            GdipDeleteBrush(br);
        }
    }

    unsafe fn fill_circle(g: GpGraphics, cx: f32, cy: f32, r: f32, color: u32) {
        let mut br: GpBrush = null_mut();
        if GdipCreateSolidFill(color, &mut br) == 0 && !br.is_null() {
            GdipFillEllipse(g, br, cx - r, cy - r, r * 2.0, r * 2.0);
            GdipDeleteBrush(br);
        }
    }

    unsafe fn make_round_pen(color: u32, width: f32) -> GpPen {
        let mut pen: GpPen = null_mut();
        if GdipCreatePen1(color, width, UNIT_WORLD, &mut pen) == 0 && !pen.is_null() {
            GdipSetPenStartCap(pen, LINE_CAP_ROUND);
            GdipSetPenEndCap(pen, LINE_CAP_ROUND);
            GdipSetPenLineJoin(pen, LINE_JOIN_ROUND);
        }
        pen
    }

    unsafe fn draw_trigger(
        g: GpGraphics,
        infill: GpPath,
        outline: GpPath,
        bb: [f32; 4],
        val: u8,
        digital: bool,
        force_active: bool,
    ) {
        fill_path_color(g, infill, COL_TRIGGER_IDLE);

        let frac = if val > 0 {
            (val as f32) / 255.0
        } else if digital {
            1.0
        } else {
            0.0
        };
        if frac > 0.01 && !infill.is_null() {
            let fill_col = if force_active {
                COL_FORCE_AMBER
            } else {
                COL_ACTIVE
            };
            let fh = (bb[3] - bb[1]) * frac;
            let fy = bb[3] - fh;
            let mut br: GpBrush = null_mut();
            if GdipCreateSolidFill(fill_col, &mut br) == 0 && !br.is_null() {
                GdipSetClipPath(g, infill, COMBINE_MODE_REPLACE);
                GdipFillRectangle(g, br, bb[0] - 6.0, fy, (bb[2] - bb[0]) + 12.0, fh + 6.0);
                GdipResetClip(g);
                GdipDeleteBrush(br);
            }
        }

        let outline_col = if force_active {
            COL_FORCE_OUTLINE
        } else if frac > 0.05 {
            COL_ACTIVE_OUTLINE
        } else {
            COL_TRIGGER_OUTLINE
        };
        fill_path_color(g, outline, outline_col);
    }

    unsafe fn draw_face_symbol(g: GpGraphics, kind: u8, cx: f32, cy: f32, color: u32) {
        let r = 13.5f32;
        let pen = make_round_pen(color, 5.2);
        if pen.is_null() {
            return;
        }
        match kind {
            0 => {
                let pts = [
                    PointF { x: cx, y: cy - r },
                    PointF {
                        x: cx + r * 0.92,
                        y: cy + r * 0.75,
                    },
                    PointF {
                        x: cx - r * 0.92,
                        y: cy + r * 0.75,
                    },
                ];
                GdipDrawPolygon(g, pen, pts.as_ptr(), 3);
            }
            1 => {
                let cr = r * 0.88;
                GdipDrawEllipse(g, pen, cx - cr, cy - cr, cr * 2.0, cr * 2.0);
            }
            2 => {
                let d = r * 0.78;
                GdipDrawLine(g, pen, cx - d, cy - d, cx + d, cy + d);
                GdipDrawLine(g, pen, cx + d, cy - d, cx - d, cy + d);
            }
            _ => {
                let d = r * 0.78;
                GdipDrawRectangle(g, pen, cx - d, cy - d, d * 2.0, d * 2.0);
            }
        }
        GdipDeletePen(pen);
    }

    unsafe fn draw_text_line(
        hdc: Hdc,
        text: &str,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        color: u32,
        font: Hfont,
        flags: u32,
    ) {
        let old_f = SelectObject(hdc, font);
        SetTextColor(hdc, color);
        SetBkMode(hdc, TRANSPARENT);
        let mut rc = Rect {
            left: x1,
            top: y1,
            right: x2,
            bottom: y2,
        };
        let w = wide(text);
        DrawTextW(hdc, w.as_ptr(), (w.len() - 1) as i32, &mut rc, flags);
        SelectObject(hdc, old_f);
    }

    #[inline]
    fn btn(mask: u32, bit: u32) -> bool {
        (mask & (1u32 << bit)) != 0
    }

    unsafe fn paint_dualsense(hdc: Hdc, w: i32, h: i32, st: &CanvasState) {
        let inp = &st.input;
        let b = inp.buttons;
        let p = &st.paths;
        let dpi = st.dpi.max(96);
        let sx = |v: i32| scale_px(v, dpi);

        // 1. Crisp Dark-Mode card background matching parent outer corners + rounded border
        let parent_br = CreateSolidBrush(GDI_PARENT_BG);
        let full = Rect {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        FillRect(hdc, &full, parent_br);
        DeleteObject(parent_br);

        let bg_br = CreateSolidBrush(GDI_CANVAS_BG);
        let border_pen = CreatePen(PS_SOLID, 1, GDI_BORDER);
        let old_br = SelectObject(hdc, bg_br);
        let old_pen = SelectObject(hdc, border_pen);
        let rad = sx(10);
        RoundRect(hdc, 0, 0, w, h, rad, rad);
        SelectObject(hdc, old_br);
        SelectObject(hdc, old_pen);
        DeleteObject(bg_br);
        DeleteObject(border_pen);

        let bot_bar_h = sx(26);
        let div_y = h - bot_bar_h;
        let div_pen = CreatePen(PS_SOLID, 1, GDI_DIVIDER);
        let old_p2 = SelectObject(hdc, div_pen);
        MoveToEx(hdc, sx(12), div_y, null_mut());
        LineTo(hdc, w - sx(12), div_y);
        SelectObject(hdc, old_p2);
        DeleteObject(div_pen);

        // Compute centered DualSense vector transform
        let pad_top = sx(8) as f32;
        let pad_bot = (bot_bar_h + sx(4)) as f32;
        let avail_h = ((h as f32) - pad_top - pad_bot).max(40.0);
        let avail_w = ((w as f32) - (sx(24) as f32)).max(40.0);
        let scale = (avail_h / vec_data::VIEW_H).min(avail_w / vec_data::VIEW_W);
        let draw_w = vec_data::VIEW_W * scale;
        let draw_h = vec_data::VIEW_H * scale;
        let ox = ((w as f32) - draw_w) * 0.5;
        let oy = pad_top + (avail_h - draw_h) * 0.5;

        // 2. Anti-aliased DualSense vector diagram via GDI+
        let mut g: GpGraphics = null_mut();
        if GdipCreateFromHDC(hdc, &mut g) == 0 && !g.is_null() {
            GdipSetSmoothingMode(g, SMOOTHING_MODE_HIGH_QUALITY);
            GdipSetPixelOffsetMode(g, PIXEL_OFFSET_MODE_HIGH_QUALITY);

            GdipTranslateWorldTransform(g, ox, oy, MATRIX_ORDER_PREPEND);
            GdipScaleWorldTransform(g, scale, scale, MATRIX_ORDER_PREPEND);

            // --- L2 & R2 Analog Triggers ---
            draw_trigger(
                g,
                p.l2_infill,
                p.l2_outline,
                vec_data::L2_RECT,
                inp.l2,
                btn(b, 6),
                inp.l2_force_status > 0,
            );
            draw_trigger(
                g,
                p.r2_infill,
                p.r2_outline,
                vec_data::R2_RECT,
                inp.r2,
                btn(b, 7),
                inp.r2_force_status > 0,
            );

            // --- L1 & R1 Bumpers ---
            let l1 = btn(b, 4);
            let r1 = btn(b, 5);
            fill_path_color(g, p.l1_infill, if l1 { COL_ACTIVE } else { COL_BUMPER_IDLE });
            fill_path_color(
                g,
                p.l1_outline,
                if l1 { COL_ACTIVE_OUTLINE } else { COL_BUMPER_OUTLINE },
            );
            fill_path_color(g, p.r1_infill, if r1 { COL_ACTIVE } else { COL_BUMPER_IDLE });
            fill_path_color(
                g,
                p.r1_outline,
                if r1 { COL_ACTIVE_OUTLINE } else { COL_BUMPER_OUTLINE },
            );

            // --- Iconic Two-Tone DualSense Body Silhouette ---
            fill_path_color(g, p.body_outer, COL_BODY_BASE);
            fill_path_color(g, p.body_left_shell, COL_SHELL_WHITE);
            fill_path_color(g, p.body_right_shell, COL_SHELL_WHITE);
            fill_path_color(g, p.body_center_chin, COL_CHIN_DARK);
            fill_path_color(g, p.body_contour, COL_BODY_CONTOUR);

            // --- Touchpad + Lightbar Contour + 2-Finger Capacitive Dots ---
            let tp_click = btn(b, 13);
            fill_path_color(
                g,
                p.trackpad_infill,
                if tp_click { COL_TP_CLICK } else { COL_TP_IDLE },
            );
            fill_path_color(
                g,
                p.trackpad_outline,
                if tp_click {
                    COL_TP_CLICK_OUTLINE
                } else {
                    COL_TP_LIGHTBAR
                },
            );

            let tp = vec_data::TRACKPAD_RECT;
            let tp_pad = 16.0f32;
            for (idx, finger) in inp.touch.iter().enumerate() {
                if finger.active {
                    let fx = tp[0]
                        + tp_pad
                        + ((finger.x.min(1919) as f32) / 1919.0) * (tp[2] - tp[0] - tp_pad * 2.0);
                    let fy = tp[1]
                        + tp_pad
                        + ((finger.y.min(1079) as f32) / 1079.0) * (tp[3] - tp[1] - tp_pad * 2.0);
                    let dot_col = if idx == 0 {
                        COL_TOUCH_DOT1
                    } else {
                        COL_TOUCH_DOT2
                    };
                    fill_circle(g, fx, fy, 17.5, dot_col);
                    let ring_pen = make_round_pen(COL_WHITE, 4.5);
                    if !ring_pen.is_null() {
                        GdipDrawEllipse(g, ring_pen, fx - 17.5, fy - 17.5, 35.0, 35.0);
                        GdipDeletePen(ring_pen);
                    }
                }
            }

            // --- Speaker Grill (5 recessed acoustic dots) ---
            for &(sdx, sdy, sr) in vec_data::SPEAKER_DOTS {
                fill_circle(g, sdx, sdy, sr, COL_SPEAKER_DOT);
            }

            // --- Create & Options Pill Buttons ---
            let create_p = btn(b, 8);
            let options_p = btn(b, 9);
            fill_path_color(
                g,
                p.create_infill,
                if create_p { COL_ACTIVE } else { COL_BTN_LIGHT_IDLE },
            );
            fill_path_color(
                g,
                p.create_outline,
                if create_p {
                    COL_ACTIVE_OUTLINE
                } else {
                    COL_BTN_LIGHT_OUTLINE
                },
            );
            fill_path_color(
                g,
                p.options_infill,
                if options_p { COL_ACTIVE } else { COL_BTN_LIGHT_IDLE },
            );
            fill_path_color(
                g,
                p.options_outline,
                if options_p {
                    COL_ACTIVE_OUTLINE
                } else {
                    COL_BTN_LIGHT_OUTLINE
                },
            );

            // --- D-Pad ---
            let d_up = matches!(inp.dpad, 7 | 0 | 1);
            let d_right = matches!(inp.dpad, 1 | 2 | 3);
            let d_down = matches!(inp.dpad, 3 | 4 | 5);
            let d_left = matches!(inp.dpad, 5 | 6 | 7);
            for (infill, outline, pressed) in [
                (p.up_infill, p.up_outline, d_up),
                (p.down_infill, p.down_outline, d_down),
                (p.left_infill, p.left_outline, d_left),
                (p.right_infill, p.right_outline, d_right),
            ] {
                fill_path_color(
                    g,
                    infill,
                    if pressed { COL_ACTIVE } else { COL_BTN_LIGHT_IDLE },
                );
                fill_path_color(
                    g,
                    outline,
                    if pressed {
                        COL_ACTIVE_OUTLINE
                    } else {
                        COL_BTN_LIGHT_OUTLINE
                    },
                );
            }

            // --- Face Buttons (Triangle / Circle / Cross / Square) ---
            let face_items = [
                (
                    p.triangle_infill,
                    p.triangle_outline,
                    vec_data::TRIANGLE_CENTER,
                    COL_TRIANGLE,
                    btn(b, 3),
                    0u8,
                ),
                (
                    p.circle_infill,
                    p.circle_outline,
                    vec_data::CIRCLE_CENTER,
                    COL_CIRCLE,
                    btn(b, 2),
                    1u8,
                ),
                (
                    p.cross_infill,
                    p.cross_outline,
                    vec_data::CROSS_CENTER,
                    COL_CROSS,
                    btn(b, 1),
                    2u8,
                ),
                (
                    p.square_infill,
                    p.square_outline,
                    vec_data::SQUARE_CENTER,
                    COL_SQUARE,
                    btn(b, 0),
                    3u8,
                ),
            ];
            for (infill, outline, (fcx, fcy), accent, pressed, kind) in face_items {
                fill_path_color(
                    g,
                    infill,
                    if pressed { accent } else { COL_BTN_LIGHT_IDLE },
                );
                fill_path_color(
                    g,
                    outline,
                    if pressed {
                        COL_WHITE
                    } else {
                        COL_BTN_LIGHT_OUTLINE
                    },
                );
                draw_face_symbol(g, kind, fcx, fcy, if pressed { COL_WHITE } else { accent });
            }

            // --- PS Home & Mic Mute ---
            let ps_p = btn(b, 12);
            fill_path_color(
                g,
                p.ps_infill,
                if ps_p { COL_ACTIVE } else { COL_BTN_DARK_IDLE },
            );
            fill_path_color(
                g,
                p.ps_outline,
                if ps_p {
                    COL_ACTIVE_OUTLINE
                } else {
                    COL_BTN_DARK_OUTLINE
                },
            );

            let mute_p = btn(b, 14);
            let mute_fill = if mute_p {
                COL_MUTE_PRESS
            } else if inp.mic_muted_hw {
                COL_MUTE_HW
            } else {
                COL_BTN_DARK_IDLE
            };
            fill_path_color(g, p.mute_infill, mute_fill);
            fill_path_color(
                g,
                p.mute_outline,
                if mute_p {
                    COL_FORCE_OUTLINE
                } else {
                    COL_BTN_DARK_OUTLINE
                },
            );

            // --- Recessed Analog Stick Wells + Guides ---
            let l3_p = btn(b, 10);
            let r3_p = btn(b, 11);
            fill_path_color(g, p.l3_well, COL_WELL_BG);
            fill_path_color(
                g,
                p.l3_surround,
                if l3_p { COL_ACTIVE_OUTLINE } else { COL_WELL_RING },
            );
            fill_path_color(g, p.r3_well, COL_WELL_BG);
            fill_path_color(
                g,
                p.r3_surround,
                if r3_p { COL_ACTIVE_OUTLINE } else { COL_WELL_RING },
            );

            let guide_pen = make_round_pen(COL_WELL_GUIDE, 3.0);
            if !guide_pen.is_null() {
                for (scx, scy) in [vec_data::L3_CENTER, vec_data::R3_CENTER] {
                    GdipDrawLine(g, guide_pen, scx - 46.0, scy, scx + 46.0, scy);
                    GdipDrawLine(g, guide_pen, scx, scy - 46.0, scx, scy + 46.0);
                }
                GdipDeletePen(guide_pen);
            }

            // --- Movable L3 & R3 Thumbsticks ---
            let max_travel = 24.0f32;
            let draw_stick_cap = |infill: GpPath,
                                  outline: GpPath,
                                  raw_x: u8,
                                  raw_y: u8,
                                  clicked: bool| {
                let dx = ((raw_x as f32 - 128.0) / 128.0) * max_travel;
                let dy = ((raw_y as f32 - 128.0) / 128.0) * max_travel;
                let moved = raw_x.abs_diff(128) > 10 || raw_y.abs_diff(128) > 10;
                let mut saved: u32 = 0;
                GdipSaveGraphics(g, &mut saved);
                GdipTranslateWorldTransform(g, dx, dy, MATRIX_ORDER_PREPEND);
                fill_path_color(
                    g,
                    infill,
                    if clicked {
                        COL_ACTIVE
                    } else if moved {
                        COL_STICK_MOVED
                    } else {
                        COL_STICK_IDLE
                    },
                );
                fill_path_color(
                    g,
                    outline,
                    if clicked || moved {
                        COL_ACTIVE_OUTLINE
                    } else {
                        COL_STICK_OUTLINE_IDLE
                    },
                );
                GdipRestoreGraphics(g, saved);
            };
            draw_stick_cap(p.l3_infill, p.l3_outline, inp.lx, inp.ly, l3_p);
            draw_stick_cap(p.r3_infill, p.r3_outline, inp.rx, inp.ry, r3_p);

            GdipDeleteGraphics(g);
        }

        // 3. Dynamic DPI-aware Side HUD Telemetry (guaranteed zero overlap with silhouette!)
        let margin = sx(14);
        let left_wing_max = ((ox as i32) - sx(8)).max(margin + sx(60));
        let right_wing_min = ((ox + draw_w) as i32 + sx(8)).min(w - margin - sx(60));

        let l2_pct = (inp.l2 as i32 * 100) / 255;
        let r2_pct = (inp.r2 as i32 * 100) / 255;
        let l2_force = inp.l2_force_status > 0;
        let r2_force = inp.r2_force_status > 0;

        let stick_lbl_y = (div_y - sx(44)).max(sx(64));
        let stick_val_y = stick_lbl_y + sx(16);

        // Left HUD wing
        draw_text_line(
            hdc,
            if st.lang == Lang::Ru { "КУРОК L2" } else { "L2 TRIGGER" },
            margin,
            sx(12),
            left_wing_max,
            sx(26),
            GDI_TEXT_MUTED,
            st.font_label,
            DT_LEFT | DT_SINGLELINE,
        );
        let l2_txt = if l2_force {
            if st.lang == Lang::Ru {
                format!("{l2_pct}% УПОР")
            } else {
                format!("{l2_pct}% FORCE")
            }
        } else {
            format!("{l2_pct}%")
        };
        draw_text_line(
            hdc,
            &l2_txt,
            margin,
            sx(28),
            left_wing_max,
            sx(50),
            if l2_force {
                GDI_TEXT_FORCE
            } else if inp.l2 > 8 {
                GDI_TEXT_ACCENT
            } else {
                GDI_TEXT_LIGHT
            },
            st.font_big,
            DT_LEFT | DT_SINGLELINE,
        );
        draw_text_line(
            hdc,
            if st.lang == Lang::Ru { "ЛЕВЫЙ СТИК" } else { "LEFT STICK" },
            margin,
            stick_lbl_y,
            left_wing_max,
            stick_lbl_y + sx(15),
            GDI_TEXT_MUTED,
            st.font_label,
            DT_LEFT | DT_SINGLELINE,
        );
        let l_stick_txt = format!("X {:>3}  Y {:>3}", inp.lx, inp.ly);
        draw_text_line(
            hdc,
            &l_stick_txt,
            margin,
            stick_val_y,
            left_wing_max,
            stick_val_y + sx(18),
            GDI_TEXT_LIGHT,
            st.font_value,
            DT_LEFT | DT_SINGLELINE,
        );

        // Right HUD wing
        draw_text_line(
            hdc,
            if st.lang == Lang::Ru { "КУРОК R2" } else { "R2 TRIGGER" },
            right_wing_min,
            sx(12),
            w - margin,
            sx(26),
            GDI_TEXT_MUTED,
            st.font_label,
            DT_RIGHT | DT_SINGLELINE,
        );
        let r2_txt = if r2_force {
            if st.lang == Lang::Ru {
                format!("{r2_pct}% УПОР")
            } else {
                format!("{r2_pct}% FORCE")
            }
        } else {
            format!("{r2_pct}%")
        };
        draw_text_line(
            hdc,
            &r2_txt,
            right_wing_min,
            sx(28),
            w - margin,
            sx(50),
            if r2_force {
                GDI_TEXT_FORCE
            } else if inp.r2 > 8 {
                GDI_TEXT_ACCENT
            } else {
                GDI_TEXT_LIGHT
            },
            st.font_big,
            DT_RIGHT | DT_SINGLELINE,
        );
        draw_text_line(
            hdc,
            if st.lang == Lang::Ru { "ПРАВЫЙ СТИК" } else { "RIGHT STICK" },
            right_wing_min,
            stick_lbl_y,
            w - margin,
            stick_lbl_y + sx(15),
            GDI_TEXT_MUTED,
            st.font_label,
            DT_RIGHT | DT_SINGLELINE,
        );
        let r_stick_txt = format!("X {:>3}  Y {:>3}", inp.rx, inp.ry);
        draw_text_line(
            hdc,
            &r_stick_txt,
            right_wing_min,
            stick_val_y,
            w - margin,
            stick_val_y + sx(18),
            GDI_TEXT_LIGHT,
            st.font_value,
            DT_RIGHT | DT_SINGLELINE,
        );

        // Bottom live pressed-button readout (format_pressed_buttons already includes Touch1/Touch2!)
        let readout = if st.connected {
            let prefix = if st.lang == Lang::Ru { "Нажато" } else { "Pressed" };
            let btns = format_pressed_buttons(inp);
            let btns_loc = if st.lang == Lang::Ru && btns == "None" {
                "Нет"
            } else {
                btns.as_str()
            };
            format!("{prefix}: {btns_loc}")
        } else {
            strings(st.lang).canvas_idle_hint.to_string()
        };
        draw_text_line(
            hdc,
            &readout,
            margin,
            div_y + sx(2),
            w - margin,
            h - sx(2),
            if st.connected {
                GDI_TEXT_LIGHT
            } else {
                GDI_TEXT_MUTED
            },
            st.font_value,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    unsafe extern "system" fn canvas_wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        wparam: Wparam,
        lparam: Lparam,
    ) -> Lresult {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CanvasState;
        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps: PaintStruct = zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = Rect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                GetClientRect(hwnd, &mut rc);
                let w = (rc.right - rc.left).max(1);
                let h = (rc.bottom - rc.top).max(1);

                let mem_dc = CreateCompatibleDC(hdc);
                if !mem_dc.is_null() {
                    let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
                    if !mem_bmp.is_null() {
                        let old_bmp = SelectObject(mem_dc, mem_bmp);
                        if let Some(st) = ptr.as_ref() {
                            paint_dualsense(mem_dc, w, h, st);
                        }
                        BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
                        SelectObject(mem_dc, old_bmp);
                        DeleteObject(mem_bmp);
                    }
                    DeleteDC(mem_dc);
                }

                EndPaint(hwnd, &ps);
                0
            }
            WM_DESTROY => {
                if !ptr.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                }
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub unsafe fn create_pad_canvas(
        parent: Hwnd,
        h_inst: Hinstance,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        dpi: u32,
        lang: Lang,
    ) -> Hwnd {
        let cls = wide("DualSenseBridgePad2DCanvas");
        let wc = WndClassExW {
            cb_size: size_of::<WndClassExW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfn_wnd_proc: canvas_wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: h_inst,
            h_icon: null_mut(),
            h_cursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
            hbr_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: cls.as_ptr(),
            h_icon_sm: null_mut(),
        };
        let _ = RegisterClassExW(&wc);

        let empty = wide("");
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            empty.as_ptr(),
            WS_CHILD,
            x,
            y,
            w,
            h,
            parent,
            null_mut(),
            h_inst,
            null_mut(),
        );
        if !hwnd.is_null() {
            let state_ptr = Box::into_raw(Box::new(CanvasState::new(dpi.max(96), lang)));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        }
        hwnd
    }

    fn canvas_visual_eq(a: &DualSenseInput, b: &DualSenseInput) -> bool {
        a.lx == b.lx
            && a.ly == b.ly
            && a.rx == b.rx
            && a.ry == b.ry
            && a.l2 == b.l2
            && a.r2 == b.r2
            && a.dpad == b.dpad
            && a.buttons == b.buttons
            && a.l2_force_status == b.l2_force_status
            && a.r2_force_status == b.r2_force_status
            && a.l2_active_effect == b.l2_active_effect
            && a.r2_active_effect == b.r2_active_effect
            && a.touch[0].active == b.touch[0].active
            && a.touch[0].x == b.touch[0].x
            && a.touch[0].y == b.touch[0].y
            && a.touch[1].active == b.touch[1].active
            && a.touch[1].x == b.touch[1].x
            && a.touch[1].y == b.touch[1].y
    }

    pub unsafe fn update_pad_canvas(
        hwnd: Hwnd,
        input: DualSenseInput,
        connected: bool,
        lang: Lang,
    ) {
        if hwnd.is_null() {
            return;
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CanvasState;
        if let Some(st) = ptr.as_mut() {
            if st.has_drawn
                && st.connected == connected
                && st.lang == lang
                && canvas_visual_eq(&st.input, &input)
            {
                return;
            }
            st.input = input;
            st.connected = connected;
            st.lang = lang;
            st.has_drawn = true;
            InvalidateRect(hwnd, null(), 0);
        }
    }

    pub unsafe fn set_pad_canvas_dpi(hwnd: Hwnd, dpi: u32) {
        if hwnd.is_null() {
            return;
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CanvasState;
        if let Some(st) = ptr.as_mut() {
            st.set_dpi(dpi);
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{create_pad_canvas, set_pad_canvas_dpi, shutdown_gdiplus, update_pad_canvas};

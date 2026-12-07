//! Flicker-free double-buffered Win32 GDI 2D DualSense controller diagram.
//! Renders a crisp top-down DualSense silhouette with live button illumination,
//! analog L2/R2 fill bars, live 2D stick deflection, L3/R3 rings, and 2-finger touchpad tracking.

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::{c_void, OsStr};
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    use dualsense_core::reports::DualSenseInput;

    use crate::bridge::format_pressed_buttons;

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
    const DT_CENTER: u32 = 0x0001;
    const DT_VCENTER: u32 = 0x0004;
    const DT_SINGLELINE: u32 = 0x0020;
    const DT_LEFT: u32 = 0x0000;
    const DT_END_ELLIPSIS: u32 = 0x8000;
    const FW_NORMAL: i32 = 400;
    const FW_BOLD: i32 = 700;
    const DEFAULT_CHARSET: u32 = 1;
    const CLEARTYPE_QUALITY: u32 = 5;
    const DEFAULT_PITCH: u32 = 0;

    // GDI COLORREF is 0x00BBGGRR
    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    const COL_CANVAS_BG: u32 = rgb(22, 25, 32);
    const COL_BORDER: u32 = rgb(52, 60, 74);
    const COL_SHELL_WHITE: u32 = rgb(224, 229, 238);
    const COL_SHELL_SHADE: u32 = rgb(196, 204, 218);
    const COL_SHELL_STROKE: u32 = rgb(120, 130, 148);
    const COL_CHIN_DARK: u32 = rgb(34, 38, 46);
    const COL_BTN_IDLE: u32 = rgb(50, 56, 68);
    const COL_BTN_STROKE: u32 = rgb(82, 92, 110);
    const COL_ACTIVE: u32 = rgb(56, 160, 255);
    const COL_ACTIVE_GLOW: u32 = rgb(120, 210, 255);
    const COL_TOUCH_DOT1: u32 = rgb(60, 230, 255);
    const COL_TOUCH_DOT2: u32 = rgb(255, 180, 60);
    const COL_TEXT_LIGHT: u32 = rgb(235, 240, 248);
    const COL_TEXT_MUTED: u32 = rgb(155, 168, 188);
    const COL_TEXT_DARK: u32 = rgb(28, 32, 40);

    const COL_TRIANGLE: u32 = rgb(78, 215, 170);
    const COL_CIRCLE: u32 = rgb(255, 105, 105);
    const COL_CROSS: u32 = rgb(120, 168, 255);
    const COL_SQUARE: u32 = rgb(230, 135, 215);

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
        fn Ellipse(hdc: Hdc, left: i32, top: i32, right: i32, bottom: i32) -> i32;
        fn Polygon(hdc: Hdc, apt: *const Point, cpt: i32) -> i32;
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

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    struct CanvasState {
        input: DualSenseInput,
        connected: bool,
        font_small: Hfont,
        font_bold: Hfont,
    }

    impl CanvasState {
        fn new() -> Self {
            unsafe {
                let face = wide("Segoe UI");
                let font_small = CreateFontW(
                    -12, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY,
                    DEFAULT_PITCH, face.as_ptr(),
                );
                let font_bold = CreateFontW(
                    -12, 0, 0, 0, FW_BOLD, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY,
                    DEFAULT_PITCH, face.as_ptr(),
                );
                Self {
                    input: DualSenseInput::default(),
                    connected: false,
                    font_small,
                    font_bold,
                }
            }
        }
    }

    impl Drop for CanvasState {
        fn drop(&mut self) {
            unsafe {
                DeleteObject(self.font_small);
                DeleteObject(self.font_bold);
            }
        }
    }

    unsafe fn draw_round_box(
        hdc: Hdc,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        r: i32,
        fill: u32,
        stroke: u32,
        pen_w: i32,
    ) {
        let br = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, pen_w, stroke);
        let old_br = SelectObject(hdc, br);
        let old_pen = SelectObject(hdc, pen);
        RoundRect(hdc, x1, y1, x2, y2, r, r);
        SelectObject(hdc, old_br);
        SelectObject(hdc, old_pen);
        DeleteObject(br);
        DeleteObject(pen);
    }

    unsafe fn draw_circle(
        hdc: Hdc,
        cx: i32,
        cy: i32,
        radius: i32,
        fill: u32,
        stroke: u32,
        pen_w: i32,
    ) {
        let br = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, pen_w, stroke);
        let old_br = SelectObject(hdc, br);
        let old_pen = SelectObject(hdc, pen);
        Ellipse(hdc, cx - radius, cy - radius, cx + radius, cy + radius);
        SelectObject(hdc, old_br);
        SelectObject(hdc, old_pen);
        DeleteObject(br);
        DeleteObject(pen);
    }

    unsafe fn draw_poly(hdc: Hdc, pts: &[Point], fill: u32, stroke: u32, pen_w: i32) {
        let br = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, pen_w, stroke);
        let old_br = SelectObject(hdc, br);
        let old_pen = SelectObject(hdc, pen);
        Polygon(hdc, pts.as_ptr(), pts.len() as i32);
        SelectObject(hdc, old_br);
        SelectObject(hdc, old_pen);
        DeleteObject(br);
        DeleteObject(pen);
    }

    unsafe fn draw_centered_text(
        hdc: Hdc,
        text: &str,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        color: u32,
        font: Hfont,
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
        DrawTextW(
            hdc,
            w.as_ptr(),
            (w.len() - 1) as i32,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        SelectObject(hdc, old_f);
    }

    #[inline]
    fn btn(mask: u32, bit: u32) -> bool {
        (mask & (1u32 << bit)) != 0
    }

    unsafe fn paint_dualsense(hdc: Hdc, w: i32, h: i32, st: &CanvasState) {
        let inp = &st.input;
        let b = inp.buttons;

        // Background + crisp card border
        let bg = CreateSolidBrush(COL_CANVAS_BG);
        let full = Rect {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        FillRect(hdc, &full, bg);
        DeleteObject(bg);
        draw_round_box(hdc, 0, 0, w, h, 10, COL_CANVAS_BG, COL_BORDER, 1);

        let cx = w / 2;
        let cy = 122;

        // --- L2 & R2 Analog Trigger Bars (top outer shoulders) ---
        let draw_trigger = |left_side: bool, val: u8, digital: bool, force_status: u8| {
            let x1 = if left_side { cx - 182 } else { cx + 96 };
            let x2 = x1 + 86;
            let y1 = 14;
            let y2 = 34;
            let pct = (val as i32 * 100) / 255;
            let active = val > 8 || digital;
            let border = if force_status > 0 {
                rgb(255, 175, 50)
            } else if active {
                COL_ACTIVE_GLOW
            } else {
                COL_BTN_STROKE
            };
            draw_round_box(hdc, x1, y1, x2, y2, 8, COL_BTN_IDLE, border, if active { 2 } else { 1 });
            let fill_w = ((x2 - x1 - 4) * (val as i32)) / 255;
            if fill_w > 2 {
                draw_round_box(hdc, x1 + 2, y1 + 2, x1 + 2 + fill_w, y2 - 2, 6, COL_ACTIVE, COL_ACTIVE, 1);
            }
            let lbl = if left_side {
                format!("L2 {}%", pct)
            } else {
                format!("R2 {}%", pct)
            };
            draw_centered_text(
                hdc,
                &lbl,
                x1,
                y1,
                x2,
                y2,
                if active { rgb(255, 255, 255) } else { COL_TEXT_LIGHT },
                st.font_bold,
            );
        };
        draw_trigger(true, inp.l2, btn(b, 6), inp.l2_force_status);
        draw_trigger(false, inp.r2, btn(b, 7), inp.r2_force_status);

        // --- L1 & R1 Bumpers ---
        let l1 = btn(b, 4);
        let r1 = btn(b, 5);
        draw_round_box(
            hdc,
            cx - 172,
            39,
            cx - 94,
            56,
            10,
            if l1 { COL_ACTIVE } else { COL_BTN_IDLE },
            if l1 { COL_ACTIVE_GLOW } else { COL_BTN_STROKE },
            if l1 { 2 } else { 1 },
        );
        draw_centered_text(hdc, "L1", cx - 172, 39, cx - 94, 56, COL_TEXT_LIGHT, st.font_bold);

        draw_round_box(
            hdc,
            cx + 94,
            39,
            cx + 172,
            56,
            10,
            if r1 { COL_ACTIVE } else { COL_BTN_IDLE },
            if r1 { COL_ACTIVE_GLOW } else { COL_BTN_STROKE },
            if r1 { 2 } else { 1 },
        );
        draw_centered_text(hdc, "R1", cx + 94, 39, cx + 172, 56, COL_TEXT_LIGHT, st.font_bold);

        // --- DualSense Iconic Two-Tone Body Silhouette ---
        // Left & Right ergonomic grips (white shell)
        let left_grip = [
            Point { x: cx - 180, y: cy - 52 },
            Point { x: cx - 122, y: cy - 64 },
            Point { x: cx - 96, y: cy + 28 },
            Point { x: cx - 150, y: cy + 104 },
            Point { x: cx - 190, y: cy + 92 },
            Point { x: cx - 208, y: cy + 20 },
        ];
        draw_poly(hdc, &left_grip, COL_SHELL_WHITE, COL_SHELL_STROKE, 2);

        let right_grip = [
            Point { x: cx + 180, y: cy - 52 },
            Point { x: cx + 122, y: cy - 64 },
            Point { x: cx + 96, y: cy + 28 },
            Point { x: cx + 150, y: cy + 104 },
            Point { x: cx + 190, y: cy + 92 },
            Point { x: cx + 208, y: cy + 20 },
        ];
        draw_poly(hdc, &right_grip, COL_SHELL_WHITE, COL_SHELL_STROKE, 2);

        // Rounded grip caps
        draw_circle(hdc, cx - 169, cy + 93, 21, COL_SHELL_SHADE, COL_SHELL_STROKE, 1);
        draw_circle(hdc, cx + 169, cy + 93, 21, COL_SHELL_SHADE, COL_SHELL_STROKE, 1);

        // Center upper white bridge + shoulders
        draw_round_box(
            hdc,
            cx - 178,
            cy - 64,
            cx + 178,
            cy + 36,
            54,
            COL_SHELL_WHITE,
            COL_SHELL_STROKE,
            2,
        );

        // Iconic matte-black DualSense lower chin housing the two analog sticks & PS button
        let chin = [
            Point { x: cx - 118, y: cy + 6 },
            Point { x: cx + 118, y: cy + 6 },
            Point { x: cx + 102, y: cy + 68 },
            Point { x: cx + 46, y: cy + 54 },
            Point { x: cx - 46, y: cy + 54 },
            Point { x: cx - 102, y: cy + 68 },
        ];
        draw_poly(hdc, &chin, COL_CHIN_DARK, COL_BTN_STROKE, 1);

        // --- Touchpad + Lightbar Glow + 2-Finger Multitouch Dots ---
        let tp_x1 = cx - 64;
        let tp_y1 = cy - 60;
        let tp_x2 = cx + 64;
        let tp_y2 = cy + 2;
        let tp_click = btn(b, 13);
        let tp_fill = if tp_click { COL_ACTIVE } else { rgb(36, 40, 49) };
        let tp_border = if tp_click { COL_ACTIVE_GLOW } else { rgb(66, 152, 255) };
        draw_round_box(hdc, tp_x1, tp_y1, tp_x2, tp_y2, 12, tp_fill, tp_border, 2);
        draw_centered_text(
            hdc,
            if tp_click { "TOUCHPAD CLICK" } else { "TOUCHPAD" },
            tp_x1,
            tp_y1,
            tp_x2,
            tp_y2,
            if tp_click { rgb(255, 255, 255) } else { rgb(105, 118, 138) },
            st.font_small,
        );

        // Live 2-finger touch dots on touchpad
        for (idx, tp) in inp.touch.iter().enumerate() {
            if tp.active {
                let fx = tp_x1 + 6 + ((tp.x as i32 * (tp_x2 - tp_x1 - 12)) / 1919);
                let fy = tp_y1 + 6 + ((tp.y as i32 * (tp_y2 - tp_y1 - 12)) / 1079);
                let col = if idx == 0 { COL_TOUCH_DOT1 } else { COL_TOUCH_DOT2 };
                draw_circle(hdc, fx, fy, 6, col, rgb(255, 255, 255), 1);
            }
        }

        // --- Create & Options Pill Buttons ---
        let create_p = btn(b, 8);
        let options_p = btn(b, 9);
        draw_round_box(
            hdc,
            cx - 84,
            cy - 48,
            cx - 72,
            cy - 28,
            6,
            if create_p { COL_ACTIVE } else { COL_BTN_IDLE },
            if create_p { COL_ACTIVE_GLOW } else { COL_BTN_STROKE },
            1,
        );
        draw_round_box(
            hdc,
            cx + 72,
            cy - 48,
            cx + 84,
            cy - 28,
            6,
            if options_p { COL_ACTIVE } else { COL_BTN_IDLE },
            if options_p { COL_ACTIVE_GLOW } else { COL_BTN_STROKE },
            1,
        );

        // --- D-Pad (Left Wing) ---
        let dpx = cx - 130;
        let dpy = cy - 16;
        let d_up = matches!(inp.dpad, 7 | 0 | 1);
        let d_right = matches!(inp.dpad, 1 | 2 | 3);
        let d_down = matches!(inp.dpad, 3 | 4 | 5);
        let d_left = matches!(inp.dpad, 5 | 6 | 7);

        let draw_dpad_arm = |x1: i32, y1: i32, x2: i32, y2: i32, pressed: bool, lbl: &str| {
            draw_round_box(
                hdc,
                x1,
                y1,
                x2,
                y2,
                6,
                if pressed { COL_ACTIVE } else { COL_BTN_IDLE },
                if pressed { COL_ACTIVE_GLOW } else { COL_BTN_STROKE },
                if pressed { 2 } else { 1 },
            );
            draw_centered_text(hdc, lbl, x1, y1, x2, y2, COL_TEXT_LIGHT, st.font_bold);
        };
        draw_dpad_arm(dpx - 10, dpy - 32, dpx + 10, dpy - 10, d_up, "^");
        draw_dpad_arm(dpx - 10, dpy + 10, dpx + 10, dpy + 32, d_down, "v");
        draw_dpad_arm(dpx - 32, dpy - 10, dpx - 10, dpy + 10, d_left, "<");
        draw_dpad_arm(dpx + 10, dpy - 10, dpx + 32, dpy + 10, d_right, ">");

        // --- PlayStation Face Buttons (Right Wing: Triangle, Circle, Cross, Square) ---
        let fcx = cx + 130;
        let fcy = cy - 16;
        let draw_face = |x: i32, y: i32, pressed: bool, accent: u32, sym: &str| {
            draw_circle(
                hdc,
                x,
                y,
                13,
                if pressed { accent } else { COL_BTN_IDLE },
                if pressed { rgb(255, 255, 255) } else { accent },
                2,
            );
            draw_centered_text(
                hdc,
                sym,
                x - 12,
                y - 12,
                x + 12,
                y + 12,
                if pressed { COL_TEXT_DARK } else { accent },
                st.font_bold,
            );
        };
        draw_face(fcx, fcy - 24, btn(b, 3), COL_TRIANGLE, "T");
        draw_face(fcx + 24, fcy, btn(b, 2), COL_CIRCLE, "O");
        draw_face(fcx, fcy + 24, btn(b, 1), COL_CROSS, "X");
        draw_face(fcx - 24, fcy, btn(b, 0), COL_SQUARE, "S");

        // --- PS Button & Mic Mute Button ---
        let ps_p = btn(b, 12);
        draw_circle(
            hdc,
            cx,
            cy + 24,
            11,
            if ps_p { COL_ACTIVE } else { COL_BTN_IDLE },
            if ps_p { COL_ACTIVE_GLOW } else { COL_BTN_STROKE },
            2,
        );
        draw_centered_text(hdc, "PS", cx - 11, cy + 13, cx + 11, cy + 35, COL_TEXT_LIGHT, st.font_small);

        let mute_p = btn(b, 14);
        draw_round_box(
            hdc,
            cx - 12,
            cy + 41,
            cx + 12,
            cy + 49,
            4,
            if mute_p {
                rgb(255, 165, 40)
            } else if inp.mic_muted_hw {
                rgb(185, 110, 25)
            } else {
                COL_BTN_IDLE
            },
            COL_BTN_STROKE,
            1,
        );

        // --- Left & Right Analog Sticks with Live Deflection + L3/R3 Click ---
        let draw_stick = |sx: i32, sy: i32, raw_x: u8, raw_y: u8, clicked: bool, tag: &str| {
            let well_r = 25;
            draw_circle(
                hdc,
                sx,
                sy,
                well_r,
                rgb(20, 22, 28),
                if clicked { COL_ACTIVE_GLOW } else { COL_BTN_STROKE },
                if clicked { 2 } else { 1 },
            );
            // Crosshair guides
            let guide_pen = CreatePen(PS_SOLID, 1, rgb(42, 48, 60));
            let old_pen = SelectObject(hdc, guide_pen);
            MoveToEx(hdc, sx - well_r + 4, sy, null_mut());
            LineTo(hdc, sx + well_r - 4, sy);
            MoveToEx(hdc, sx, sy - well_r + 4, null_mut());
            LineTo(hdc, sx, sy + well_r - 4);
            SelectObject(hdc, old_pen);
            DeleteObject(guide_pen);

            let dx = ((raw_x as i32 - 128) * 14) / 128;
            let dy = ((raw_y as i32 - 128) * 14) / 128;
            let moved = raw_x.abs_diff(128) > 10 || raw_y.abs_diff(128) > 10;
            draw_circle(
                hdc,
                sx + dx,
                sy + dy,
                12,
                if clicked {
                    COL_ACTIVE
                } else if moved {
                    rgb(70, 120, 185)
                } else {
                    rgb(62, 68, 82)
                },
                if clicked || moved { COL_ACTIVE_GLOW } else { rgb(115, 126, 145) },
                2,
            );
            draw_centered_text(hdc, tag, sx + dx - 10, sy + dy - 10, sx + dx + 10, sy + dy + 10, COL_TEXT_LIGHT, st.font_small);
        };
        draw_stick(cx - 64, cy + 36, inp.lx, inp.ly, btn(b, 10), "L");
        draw_stick(cx + 64, cy + 36, inp.rx, inp.ry, btn(b, 11), "R");

        // --- Live Pressed-Button & Stick Readout Bar at Bottom of Canvas ---
        let old_f = SelectObject(hdc, st.font_small);
        SetBkMode(hdc, TRANSPARENT);
        let readout = if st.connected {
            format!(
                "Pressed: {}   |   L({},{})  R({},{})",
                format_pressed_buttons(inp),
                inp.lx,
                inp.ly,
                inp.rx,
                inp.ry
            )
        } else {
            "Connect a Bluetooth DualSense to see live button presses, sticks & touchpad here."
                .to_string()
        };
        SetTextColor(
            hdc,
            if st.connected { COL_TEXT_LIGHT } else { COL_TEXT_MUTED },
        );
        let mut r_bot = Rect {
            left: 12,
            top: h - 24,
            right: w - 12,
            bottom: h - 4,
        };
        let w_txt = wide(&readout);
        DrawTextW(
            hdc,
            w_txt.as_ptr(),
            (w_txt.len() - 1) as i32,
            &mut r_bot,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        SelectObject(hdc, old_f);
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
                let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
                let old_bmp = SelectObject(mem_dc, mem_bmp);

                if let Some(st) = ptr.as_ref() {
                    paint_dualsense(mem_dc, w, h, st);
                }

                BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
                SelectObject(mem_dc, old_bmp);
                DeleteObject(mem_bmp);
                DeleteDC(mem_dc);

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
            h_cursor: null_mut(),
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
            let state_ptr = Box::into_raw(Box::new(CanvasState::new()));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        }
        hwnd
    }

    pub unsafe fn update_pad_canvas(hwnd: Hwnd, input: DualSenseInput, connected: bool) {
        if hwnd.is_null() {
            return;
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CanvasState;
        if let Some(st) = ptr.as_mut() {
            st.input = input;
            st.connected = connected;
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{create_pad_canvas, update_pad_canvas};

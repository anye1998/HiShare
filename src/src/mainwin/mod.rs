#![cfg(windows)]

mod history;

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, GetMonitorInfoW, InvalidateRect,
    MonitorFromWindow, ScreenToClient, SelectObject, SetBkMode, SetTextColor, UpdateWindow,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY, TRANSPARENT, DT_CENTER, DT_END_ELLIPSIS,
    DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, HDC,
    PAINTSTRUCT,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, GetClientRect, GetWindowLongPtrW,
    IsIconic, IsZoomed, KillTimer, LoadCursorW, PostQuitMessage,
    RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, CS_DBLCLKS, GWLP_USERDATA, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
    HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW,
    MINMAXINFO, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER, SW_MAXIMIZE, SW_MINIMIZE,
    SW_RESTORE, SW_SHOW, WM_CLOSE, WM_CREATE, WM_DESTROY, WM_DPICHANGED,
    WM_DROPFILES, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCACTIVATE, WM_NCHITTEST, WM_PAINT,
    WM_QUERYENDSESSION, WM_SETTINGCHANGE, WM_SIZE, WM_TIMER, WNDCLASSW,
};

use crate::peers::{self, PeerInfo};
use crate::ui::font::{ui as ui_font, WEIGHT_BOLD, WEIGHT_NORMAL};
use crate::ui::text::wide;
use crate::ui::theme::{self, px, Palette};

const CLASS_NAME: &str = "HiShareMainWindow";
const TITLE: &str = "HiShare";
const TIMER_ID: usize = 1;
const TIMER_MS: u32 = 700;
const WM_THEMECHANGED: u32 = 0x031D;

const PAGE_SEND: u8 = 0;
const PAGE_DEVICES: u8 = 1;
const PAGE_HISTORY: u8 = 2;
const PAGE_SETTINGS: u8 = 3;

const HIT_MIN: u32 = 10;
const HIT_MAX: u32 = 11;
const HIT_CLOSE: u32 = 12;
const HIT_NAV_BASE: u32 = 20;
const HIT_ADD_FILES: u32 = 30;
const HIT_ADD_FOLDER: u32 = 31;
const HIT_CLEAR_FILES: u32 = 32;
const HIT_SEND: u32 = 33;
const HIT_RESCAN_MAIN: u32 = 34;
const HIT_CANCEL_SEND: u32 = 35;
const HIT_REMOVE_BASE: u32 = 3000;
const HIT_PEER_BASE: u32 = 4000;
const HIT_DEVICE_BASE: u32 = 4500;
const HIT_FILTER_ALL: u32 = 5000;
const HIT_FILTER_SEND: u32 = 5001;
const HIT_FILTER_RECV: u32 = 5002;
const HIT_OPEN_LOG: u32 = 5003;
const HIT_PICK_DIR: u32 = 6000;
const HIT_TOGGLE_AUTO: u32 = 6001;
const HIT_TOGGLE_STARTUP: u32 = 6002;
const HIT_TOGGLE_MENU: u32 = 6003;
const HIT_TOGGLE_DROP: u32 = 6004;
const HIT_THEME_SYS: u32 = 6010;
const HIT_THEME_LIGHT: u32 = 6011;
const HIT_THEME_DARK: u32 = 6012;
const HIT_OPEN_DIR: u32 = 6013;
const HIT_OPEN_DATA: u32 = 6014;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static INITIAL_FILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static SHOW_ON_START: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct Hit {
    id: u32,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
}

impl Hit {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x1 && x < self.x2 && y >= self.y1 && y < self.y2
    }
}

struct Fonts {
    title: isize,
    h2: isize,
    body: isize,
    small: isize,
    big: isize,
}

impl Fonts {
    fn new(dpi: i32) -> Self {
        unsafe {
            Self {
                title: ui_font(px(18, dpi), WEIGHT_BOLD) as isize,
                h2: ui_font(px(14, dpi), WEIGHT_BOLD) as isize,
                body: ui_font(px(13, dpi), WEIGHT_NORMAL) as isize,
                small: ui_font(px(12, dpi), WEIGHT_NORMAL) as isize,
                big: ui_font(px(28, dpi), WEIGHT_BOLD) as isize,
            }
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for f in [self.title, self.h2, self.body, self.small, self.big] {
                if f != 0 {
                    DeleteObject(f as _);
                }
            }
        }
    }
}

struct State {
    hwnd: HWND,
    page: u8,
    dpi: i32,
    w: i32,
    h: i32,
    files: Vec<PathBuf>,
    drag_over: bool,
    hover: u32,
    press: u32,
    hits: Vec<Hit>,
    history: Vec<history::Row>,
    hist_stamp: Option<(u64, u64)>,
    hist_filter: u8,
    hist_scroll: i32,
    fonts: Fonts,
    timer_on: bool,
    sig: u64,
    toast: Option<(String, bool, Instant)>,
    auto_close_after_send: bool,
}

impl State {
    fn set_toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some((text.into(), error, Instant::now() + Duration::from_secs(4)));
    }
}

struct DrawnHit {
    #[allow(dead_code)]
    id: u32,
}

fn state_of(hwnd: HWND) -> *mut State {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State }
}

fn hit_at(st: &State, x: i32, y: i32) -> u32 {
    for h in st.hits.iter().rev() {
        if h.contains(x, y) {
            return h.id;
        }
    }
    0
}

fn add_hit(st: &mut State, id: u32, x1: i32, y1: i32, x2: i32, y2: i32) {
    st.hits.push(Hit { id, x1, y1, x2, y2 });
}

fn set_dwm_attr(hwnd: HWND, attr: u32, value: u32) {
    unsafe {
        let lib = LoadLibraryW(wide("dwmapi.dll").as_ptr());
        if lib.is_null() {
            return;
        }
        let Some(addr) = GetProcAddress(lib, b"DwmSetWindowAttribute\0".as_ptr()) else {
            return;
        };
        let f: unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> i32 =
            std::mem::transmute(addr);
        let _ = f(hwnd, attr, &value as *const u32 as *const c_void, 4);
    }
}

fn apply_window_theme(hwnd: HWND) {
    let dark = u32::from(theme::is_dark());
    set_dwm_attr(hwnd, 20, dark);
    set_dwm_attr(hwnd, 33, 2);
}

fn human_size(bytes: u64) -> String {
    crate::human::bytes(bytes)
}

fn path_size(path: &PathBuf) -> (u64, bool) {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => (0, true),
        Ok(meta) => (meta.len(), false),
        Err(_) => (0, false),
    }
}

fn add_files_with_source(st: &mut State, paths: Vec<PathBuf>, external: bool) {
    let mut added = 0usize;
    let mut any_valid = false;
    for path in paths {
        if !path.exists() {
            continue;
        }
        any_valid = true;
        if st.files.iter().any(|p| p == &path) {
            continue;
        }
        st.files.push(path);
        added += 1;
    }
    if external && any_valid {
        st.page = PAGE_SEND;
        st.auto_close_after_send = true;
    }
    if added > 0 {
        if !external {
            st.page = PAGE_SEND;
        }
        st.set_toast(format!("已添加 {added} 项"), false);
    }
}

fn add_files(st: &mut State, paths: Vec<PathBuf>) {
    add_files_with_source(st, paths, false);
}

fn add_files_external(st: &mut State, paths: Vec<PathBuf>) {
    add_files_with_source(st, paths, true);
}

fn refresh_history_if_changed(st: &mut State) {
    let path = crate::history::log_file();
    let meta = std::fs::metadata(&path).ok();
    let stamp = meta.as_ref().map(|m| {
        let modified = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        (modified, m.len())
    });
    if st.hist_stamp != stamp || (st.hist_stamp.is_none() && !st.history.is_empty()) {
        st.hist_stamp = stamp;
        st.history = history::load();
        let max = st.history.len() as i32;
        if st.hist_scroll >= max {
            st.hist_scroll = 0;
        }
    }
}

fn signature(st: &State) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let view = peers::view();
    view.revision.hash(&mut hasher);
    for p in &view.peers {
        p.host.hash(&mut hasher);
        peers::online(p).hash(&mut hasher);
    }
    for p in &view.selected {
        p.host.hash(&mut hasher);
    }
    for t in crate::progress::snapshot() {
        t.target.hash(&mut hasher);
        t.written.hash(&mut hasher);
        t.total.hash(&mut hasher);
        t.speed_kb.hash(&mut hasher);
        t.state.hash(&mut hasher);
        t.outgoing.hash(&mut hasher);
    }
    let path = crate::history::log_file();
    if let Ok(m) = std::fs::metadata(&path) {
        m.len().hash(&mut hasher);
        if let Ok(t) = m.modified() {
            t.duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
                .hash(&mut hasher);
        }
    }
    st.hist_filter.hash(&mut hasher);
    st.files.len().hash(&mut hasher);
    st.page.hash(&mut hasher);
    st.hist_scroll.hash(&mut hasher);
    hasher.finish()
}

fn refresh_dynamic(st: &mut State) -> bool {
    refresh_history_if_changed(st);
    if let Some((_, _, until)) = &st.toast {
        if Instant::now() >= *until {
            st.toast = None;
        }
    }
    let sig = signature(st);
    if sig != st.sig {
        st.sig = sig;
        true
    } else {
        false
    }
}

fn ensure_timer(st: &mut State) {
    if !st.timer_on {
        unsafe {
            SetTimer(st.hwnd, TIMER_ID, TIMER_MS, None);
        }
        st.timer_on = true;
    }
}

fn stop_timer(st: &mut State) {
    if st.timer_on {
        unsafe {
            KillTimer(st.hwnd, TIMER_ID);
        }
        st.timer_on = false;
    }
}

fn invalidate(hwnd: HWND) {
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

// ---------------------------------------------------------------- drawing helpers

unsafe fn text(
    hdc: HDC,
    font: isize,
    color: u32,
    mut rc: RECT,
    value: &str,
    flags: u32,
) {
    if font != 0 {
        SelectObject(hdc, font as _);
    }
    SetTextColor(hdc, color);
    let data = wide(value);
    DrawTextW(hdc, data.as_ptr(), -1, &mut rc, flags | DT_NOPREFIX);
}

fn rc(x1: i32, y1: i32, x2: i32, y2: i32) -> RECT {
    RECT { left: x1, top: y1, right: x2, bottom: y2 }
}

unsafe fn fill(hdc: HDC, x1: i32, y1: i32, x2: i32, y2: i32, color: u32) {
    crate::ui::draw::fill(hdc, x1, y1, x2, y2, color);
}

unsafe fn round_card(
    hdc: HDC,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    radius: i32,
    fill_color: u32,
    border: u32,
) {
    crate::ui::draw::round_fill_stroke(hdc, x1, y1, x2, y2, radius * 2, fill_color, border);
}

unsafe fn draw_button(
    st: &mut State,
    hdc: HDC,
    id: u32,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    label: &str,
    primary: bool,
    enabled: bool,
    pal: Palette,
    font: isize,
) {
    let dpi = st.dpi;
    let hovered = st.hover == id && enabled;
    let radius = px(8, dpi);
    let (bg, fg) = if primary {
        if !enabled {
            (pal.line, pal.hint)
        } else if hovered {
            (pal.accent_hover, pal.on_accent)
        } else {
            (pal.accent, pal.on_accent)
        }
    } else if hovered {
        (pal.hover, pal.main)
    } else {
        (pal.surface, pal.main)
    };
    round_card(hdc, x1, y1, x2, y2, radius, bg, if primary { bg } else { pal.border });
    text(
        hdc,
        font,
        fg,
        rc(x1, y1, x2, y2),
        label,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER,
    );
    if enabled {
        add_hit(st, id, x1, y1, x2, y2);
    }
}

unsafe fn draw_toggle(
    st: &mut State,
    hdc: HDC,
    id: u32,
    x_right: i32,
    cy: i32,
    on: bool,
    pal: Palette,
) {
    let dpi = st.dpi;
    let w = px(42, dpi);
    let h = px(24, dpi);
    let x1 = x_right - w;
    let y1 = cy - h / 2;
    let hovered = st.hover == id;
    let bg = if on {
        if hovered {
            pal.accent_hover
        } else {
            pal.accent
        }
    } else if hovered {
        pal.border
    } else {
        pal.line
    };
    crate::ui::draw::round_fill(hdc, x1, y1, x_right, y1 + h, h, bg);
    let r = px(9, dpi);
    let cx = if on { x_right - h / 2 } else { x1 + h / 2 };
    crate::ui::draw::circle(hdc, cx, cy, r, pal.on_accent);
    add_hit(st, id, x1 - px(4, dpi), y1 - px(4, dpi), x_right + px(4, dpi), y1 + h + px(4, dpi));
}

unsafe fn draw_check(
    st: &mut State,
    hdc: HDC,
    id: u32,
    cx: i32,
    cy: i32,
    selected: bool,
    enabled: bool,
    pal: Palette,
) {
    let r = px(9, st.dpi);
    if selected {
        crate::ui::draw::circle(hdc, cx, cy, r, pal.accent);
        let pen = windows_sys::Win32::Graphics::Gdi::CreatePen(0, px(2, st.dpi).max(2), pal.on_accent);
        let old = SelectObject(hdc, pen as _);
        let pts = [
            POINT { x: cx - px(4, st.dpi), y: cy + px(1, st.dpi) },
            POINT { x: cx - px(1, st.dpi), y: cy + px(4, st.dpi) },
            POINT { x: cx + px(5, st.dpi), y: cy - px(3, st.dpi) },
        ];
        windows_sys::Win32::Graphics::Gdi::Polyline(hdc, pts.as_ptr(), 3);
        SelectObject(hdc, old);
        DeleteObject(pen as _);
    } else {
        let stroke = if enabled { pal.border } else { pal.line };
        crate::ui::draw::circle_fill_stroke(hdc, cx, cy, r, pal.surface, stroke);
    }
    let _ = id;
    let _ = st;
}

// ---------------------------------------------------------------- paint root

unsafe fn draw_side_icon(
    hdc: HDC,
    kind: usize,
    cx: i32,
    cy: i32,
    dpi: i32,
    scale: i32,
    color: u32,
) {
    use windows_sys::Win32::Graphics::Gdi::{CreatePen, LineTo, MoveToEx, Polyline};
    let px = |v: i32| theme::px(v * scale, dpi);
    let stroke = px(2).max(2);
    match kind {
        0 => {
            let pen = CreatePen(0, stroke, color);
            let old = SelectObject(hdc, pen as _);
            MoveToEx(hdc, cx - px(7), cy + px(7), std::ptr::null_mut());
            LineTo(hdc, cx + px(7), cy - px(7));
            let pts = [
                POINT { x: cx + px(1), y: cy - px(7) },
                POINT { x: cx + px(7), y: cy - px(7) },
                POINT { x: cx + px(7), y: cy - px(1) },
            ];
            Polyline(hdc, pts.as_ptr(), 3);
            SelectObject(hdc, old);
            DeleteObject(pen as _);
        }
        1 => {
            crate::ui::draw::round_stroke(
                hdc,
                cx - px(6),
                cy - px(9),
                cx + px(6),
                cy + px(9),
                px(8),
                color,
                stroke,
            );
            crate::ui::draw::circle(hdc, cx, cy + px(6), px(1).max(2), color);
        }
        2 => {
            crate::ui::draw::circle_stroke(hdc, cx, cy, px(8), color, stroke);
            let pen = CreatePen(0, stroke, color);
            let old = SelectObject(hdc, pen as _);
            MoveToEx(hdc, cx, cy - px(4), std::ptr::null_mut());
            LineTo(hdc, cx, cy);
            LineTo(hdc, cx + px(4), cy + px(2));
            SelectObject(hdc, old);
            DeleteObject(pen as _);
        }
        _ => {
            crate::ui::draw::circle_stroke(hdc, cx, cy, px(4), color, stroke);
            let pen = CreatePen(0, stroke, color);
            let old = SelectObject(hdc, pen as _);
            let dirs = [
                (0, -10),
                (7, -7),
                (10, 0),
                (7, 7),
                (0, 10),
                (-7, 7),
                (-10, 0),
                (-7, -7),
            ];
            for (dx, dy) in dirs {
                let ix = cx + dx * px(5) / 10;
                let iy = cy + dy * px(5) / 10;
                let ox = cx + dx * px(9) / 10;
                let oy = cy + dy * px(9) / 10;
                MoveToEx(hdc, ix, iy, std::ptr::null_mut());
                LineTo(hdc, ox, oy);
            }
            SelectObject(hdc, old);
            DeleteObject(pen as _);
        }
    }
}

unsafe fn paint_window(st: &mut State, hdc: HDC, w: i32, h: i32) {
    st.hits.clear();
    let dpi = st.dpi;
    let pal = theme::palette();
    let _ = st.hist_stamp.is_some();
    fill(hdc, 0, 0, w, h, pal.bg);

    let sidebar_w = px(208, dpi);
    let title_h = px(40, dpi);

    // sidebar
    fill(hdc, 0, 0, sidebar_w, h, pal.sidebar);
    fill(hdc, sidebar_w - 1, 0, sidebar_w, h, pal.line);

    // logo
    let lr = px(9, dpi);
    crate::ui::draw::round_fill(hdc, px(18, dpi), px(18, dpi), px(52, dpi), px(52, dpi), lr, pal.accent);
    draw_side_icon(hdc, 0, px(35, dpi), px(35, dpi), dpi, 1, pal.on_accent);
    text(
        hdc,
        st.fonts.h2,
        pal.main,
        rc(px(62, dpi), px(15, dpi), sidebar_w - px(8, dpi), px(39, dpi)),
        "HiShare",
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
    text(
        hdc,
        st.fonts.small,
        pal.sub,
        rc(px(62, dpi), px(36, dpi), sidebar_w - px(8, dpi), px(55, dpi)),
        "局域网极速互传",
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );

    // nav
    let navs = [
        (PAGE_SEND, "发送"),
        (PAGE_DEVICES, "设备"),
        (PAGE_HISTORY, "传输记录"),
        (PAGE_SETTINGS, "设置"),
    ];
    let nav_h = px(44, dpi);
    let nav_gap = px(6, dpi);
    let mut ny = px(106, dpi);
    for (idx, (page, label)) in navs.iter().enumerate() {
        let id = HIT_NAV_BASE + idx as u32;
        let x1 = px(12, dpi);
        let x2 = sidebar_w - px(12, dpi);
        let active = st.page == *page;
        if active {
            crate::ui::draw::round_fill(hdc, x1, ny, x2, ny + nav_h, px(9, dpi), pal.accent_soft);
            fill(hdc, px(2, dpi), ny + px(11, dpi), px(5, dpi), ny + nav_h - px(11, dpi), pal.accent);
        } else if st.hover == id {
            crate::ui::draw::round_fill(hdc, x1, ny, x2, ny + nav_h, px(9, dpi), pal.hover);
        }
        let icon_color = if active { pal.accent } else { pal.sub };
        draw_side_icon(hdc, idx, px(36, dpi), ny + nav_h / 2, dpi, 1, icon_color);
        text(
            hdc,
            if active { st.fonts.h2 } else { st.fonts.body },
            if active { pal.accent } else { pal.main },
            rc(px(58, dpi), ny, x2 - px(8, dpi), ny + nav_h),
            label,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
        );
        add_hit(st, id, x1, ny, x2, ny + nav_h);
        ny += nav_h + nav_gap;
    }

    // sidebar footer
    let fw1 = px(12, dpi);
    let fw2 = sidebar_w - px(12, dpi);
    let fh1 = h - px(102, dpi);
    let fh2 = h - px(16, dpi);
    round_card(hdc, fw1, fh1, fw2, fh2, px(10, dpi), pal.surface, pal.border);
    crate::ui::draw::circle(hdc, fw1 + px(16, dpi), fh1 + px(20, dpi), px(4, dpi), pal.success);
    text(
        hdc,
        st.fonts.small,
        pal.main,
        rc(fw1 + px(26, dpi), fh1 + px(10, dpi), fw2 - px(8, dpi), fh1 + px(30, dpi)),
        "接收服务运行中",
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
    let name = crate::tray::device_name();
    text(
        hdc,
        st.fonts.small,
        pal.sub,
        rc(fw1 + px(12, dpi), fh1 + px(34, dpi), fw2 - px(8, dpi), fh1 + px(52, dpi)),
        &name,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
    let local = crate::net::text();
    text(
        hdc,
        st.fonts.small,
        pal.hint,
        rc(fw1 + px(12, dpi), fh1 + px(50, dpi), fw2 - px(8, dpi), fh1 + px(68, dpi)),
        &local,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );

    // titlebar content
    let titles = ["发送", "设备", "传输记录", "设置"];
    let page = st.page.min(3) as usize;
    text(
        hdc,
        st.fonts.title,
        pal.main,
        rc(sidebar_w + px(28, dpi), px(6, dpi), w - px(160, dpi), title_h),
        titles[page],
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
    // window buttons
    let bw = px(46, dpi);
    let bx = w - bw * 3;
    for (i, id) in [HIT_MIN, HIT_MAX, HIT_CLOSE].iter().enumerate() {
        let x1 = bx + bw * i as i32;
        let hov = st.hover == *id;
        if hov {
            fill(
                hdc,
                x1,
                0,
                x1 + bw,
                title_h,
                if *id == HIT_CLOSE {
                    0x001C_2BC4
                } else {
                    pal.hover
                },
            );
        }
        let fg = if hov && *id == HIT_CLOSE { 0x00FF_FFFF } else { pal.sub };
        let cx = x1 + bw / 2;
        let cy = title_h / 2;
        let ic = px(5, dpi);
        let pen = windows_sys::Win32::Graphics::Gdi::CreatePen(0, 1, fg);
        let old = SelectObject(hdc, pen as _);
        match *id {
            HIT_MIN => {
                windows_sys::Win32::Graphics::Gdi::MoveToEx(hdc, cx - ic, cy, std::ptr::null_mut());
                windows_sys::Win32::Graphics::Gdi::LineTo(hdc, cx + ic + 1, cy);
            }
            HIT_MAX => {
                if IsZoomed(st.hwnd) != 0 {
                    windows_sys::Win32::Graphics::Gdi::Polyline(
                        hdc,
                        [
                            POINT { x: cx - ic, y: cy - px(2, dpi) },
                            POINT { x: cx + px(3, dpi), y: cy - px(2, dpi) },
                            POINT { x: cx + px(3, dpi), y: cy + ic },
                            POINT { x: cx - px(2, dpi), y: cy + ic },
                            POINT { x: cx - px(2, dpi), y: cy - px(1, dpi) },
                        ]
                        .as_ptr(),
                        5,
                    );
                    windows_sys::Win32::Graphics::Gdi::Polyline(
                        hdc,
                        [
                            POINT { x: cx - px(4, dpi), y: cy - px(1, dpi) },
                            POINT { x: cx - px(4, dpi), y: cy + ic },
                            POINT { x: cx + ic, y: cy + ic },
                            POINT { x: cx + ic, y: cy + px(2, dpi) },
                        ]
                        .as_ptr(),
                        4,
                    );
                } else {
                    windows_sys::Win32::Graphics::Gdi::Polyline(
                        hdc,
                        [
                            POINT { x: cx - ic, y: cy - ic },
                            POINT { x: cx + ic, y: cy - ic },
                            POINT { x: cx + ic, y: cy + ic },
                            POINT { x: cx - ic, y: cy + ic },
                            POINT { x: cx - ic, y: cy - ic },
                        ]
                        .as_ptr(),
                        5,
                    );
                }
            }
            _ => {
                windows_sys::Win32::Graphics::Gdi::MoveToEx(hdc, cx - ic, cy - ic, std::ptr::null_mut());
                windows_sys::Win32::Graphics::Gdi::LineTo(hdc, cx + ic + 1, cy + ic + 1);
                windows_sys::Win32::Graphics::Gdi::MoveToEx(hdc, cx + ic, cy - ic, std::ptr::null_mut());
                windows_sys::Win32::Graphics::Gdi::LineTo(hdc, cx - ic - 1, cy + ic + 1);
            }
        }
        SelectObject(hdc, old);
        DeleteObject(pen as _);
        add_hit(st, *id, x1, 0, x1 + bw, title_h);
    }

    let x0 = sidebar_w + px(28, dpi);
    let x1 = w - px(28, dpi);
    let y0 = px(54, dpi);
    let y1 = h - px(18, dpi);

    match st.page {
        PAGE_SEND => paint_send(st, hdc, x0, y0, x1, y1, pal),
        PAGE_DEVICES => paint_devices(st, hdc, x0, y0, x1, y1, pal),
        PAGE_HISTORY => paint_history(st, hdc, x0, y0, x1, y1, pal),
        _ => paint_settings(st, hdc, x0, y0, x1, y1, pal),
    }

    if st.drag_over && st.page == PAGE_SEND {
        crate::ui::draw::round_stroke(hdc, x0 - px(6, dpi), y0 - px(6, dpi), x1 + px(6, dpi), y1 + px(6, dpi), px(12, dpi), pal.accent, px(2, dpi));
    }
}

// ---------------------------------------------------------------- send page

unsafe fn paint_send(st: &mut State, hdc: HDC, x0: i32, y0: i32, x1: i32, y1: i32, pal: Palette) {
    let dpi = st.dpi;
    let mut y = y0;

    // drop zone
    let dz_h = px(86, dpi);
    let dz_hover = st.hover == HIT_ADD_FILES;
    let dz_fill = if st.drag_over {
        pal.accent_soft
    } else if dz_hover {
        pal.hover
    } else {
        pal.surface
    };
    let dz_border = if st.drag_over || dz_hover { pal.accent } else { pal.border };
    round_card(hdc, x0, y, x1, y + dz_h, px(12, dpi), dz_fill, dz_border);
    let cx = (x0 + x1) / 2;
    crate::ui::draw::circle(hdc, cx, y + px(24, dpi), px(16, dpi), pal.accent_soft);
    text(
        hdc,
        st.fonts.h2,
        pal.accent,
        rc(cx - px(16, dpi), y + px(8, dpi), cx + px(16, dpi), y + px(40, dpi)),
        "↑",
        DT_CENTER | DT_SINGLELINE | DT_VCENTER,
    );
    text(
        hdc,
        st.fonts.h2,
        pal.main,
        rc(x0 + px(16, dpi), y + px(44, dpi), x1 - px(16, dpi), y + px(64, dpi)),
        "拖放文件或文件夹到这里",
        DT_CENTER | DT_SINGLELINE | DT_VCENTER,
    );
    text(
        hdc,
        st.fonts.small,
        pal.sub,
        rc(x0 + px(16, dpi), y + px(62, dpi), x1 - px(16, dpi), y + px(82, dpi)),
        "也可以点击此处选择文件 · 支持多文件与整个文件夹",
        DT_CENTER | DT_SINGLELINE | DT_VCENTER,
    );
    add_hit(st, HIT_ADD_FILES, x0, y, x1, y + dz_h);
    y += dz_h + px(10, dpi);

    // add buttons row
    let bh = px(32, dpi);
    draw_button(st, hdc, HIT_ADD_FILES, x0, y, x0 + px(92, dpi), y + bh, "添加文件", false, true, pal, st.fonts.small);
    draw_button(st, hdc, HIT_ADD_FOLDER, x0 + px(102, dpi), y, x0 + px(216, dpi), y + bh, "添加文件夹", false, true, pal, st.fonts.small);
    if !st.files.is_empty() {
        draw_button(st, hdc, HIT_CLEAR_FILES, x1 - px(78, dpi), y, x1, y + bh, "清空列表", false, true, pal, st.fonts.small);
    }
    y += bh + px(12, dpi);

    // files card
    if !st.files.is_empty() {
        let total: u64 = st.files.iter().map(|p| path_size(p).0).sum();
        let shown = st.files.len().min(3);
        let more = st.files.len() > shown;
        let card_h = px(32, dpi) + shown as i32 * px(36, dpi) + if more { px(22, dpi) } else { 0 } + px(4, dpi);
        round_card(hdc, x0, y, x1, y + card_h, px(10, dpi), pal.surface, pal.border);
        text(
            hdc,
            st.fonts.small,
            pal.sub,
            rc(x0 + px(14, dpi), y + px(4, dpi), x1 - px(14, dpi), y + px(30, dpi)),
            &format!("待发送 · {} 项 · {}", st.files.len(), human_size(total)),
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
        );
        let mut ry = y + px(32, dpi);
        let row_h = px(36, dpi);
        for i in 0..shown {
            let path = &st.files[i];
            let id = HIT_REMOVE_BASE + i as u32;
            if st.hover == id || st.hover == 3100 + i as u32 {
                fill(hdc, x0 + px(4, dpi), ry, x1 - px(4, dpi), ry + row_h, pal.hover);
            }
            let mut tile = px(24, dpi);
            let _ = &mut tile;
            let (_, is_dir) = path_size(path);
            let tx = x0 + px(12, dpi);
            let ty = ry + (row_h - px(24, dpi)) / 2;
            crate::ui::draw::round_fill(hdc, tx, ty, tx + px(24, dpi), ty + px(24, dpi), px(6, dpi), pal.accent_soft);
            text(
                hdc,
                st.fonts.small,
                pal.accent,
                rc(tx, ty, tx + px(24, dpi), ty + px(24, dpi)),
                if is_dir { "夹" } else { "文" },
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            text(
                hdc,
                st.fonts.body,
                pal.main,
                rc(tx + px(34, dpi), ry, x1 - px(120, dpi), ry + row_h),
                &name,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            let (size, _) = path_size(path);
            let size_text = if is_dir { "文件夹".to_string() } else { human_size(size) };
            text(
                hdc,
                st.fonts.small,
                pal.sub,
                rc(x1 - px(118, dpi), ry, x1 - px(54, dpi), ry + row_h),
                &size_text,
                DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            text(
                hdc,
                st.fonts.small,
                if st.hover == id { pal.error } else { pal.accent },
                rc(x1 - px(50, dpi), ry, x1 - px(12, dpi), ry + row_h),
                "移除",
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
            add_hit(st, id, x1 - px(60, dpi), ry, x1 - px(4, dpi), ry + row_h);
            ry += row_h;
        }
        if more {
            text(
                hdc,
                st.fonts.small,
                pal.hint,
                rc(x0, ry, x1, ry + px(20, dpi)),
                &format!("还有 {} 项未显示", st.files.len() - shown),
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
        }
        y += card_h + px(12, dpi);
    }

    // bottom bars
    let bar_h = px(42, dpi);
    let bar_y = y1 - bar_h;
    let tasks = crate::progress::snapshot();
    let task_show = tasks.len().min(2);
    let prog_h = if task_show == 0 {
        0
    } else {
        px(30, dpi) + task_show as i32 * px(30, dpi) + px(4, dpi)
    };
    let prog_y = bar_y - px(8, dpi) - prog_h;
    if prog_h > 0 {
        round_card(hdc, x0, prog_y, x1, prog_y + prog_h, px(10, dpi), pal.surface, pal.border);
        text(
            hdc,
            st.fonts.small,
            pal.sub,
            rc(x0 + px(12, dpi), prog_y + px(3, dpi), x0 + px(160, dpi), prog_y + px(28, dpi)),
            &format!("正在传输 · {} 个任务", tasks.len()),
            DT_LEFT | DT_SINGLELINE | DT_VCENTER,
        );
        let cx2 = x1 - px(12, dpi);
        let cancel_hover = st.hover == HIT_CANCEL_SEND;
        text(
            hdc,
            st.fonts.small,
            if cancel_hover { pal.error } else { pal.sub },
            rc(cx2 - px(48, dpi), prog_y + px(3, dpi), cx2, prog_y + px(28, dpi)),
            "取消",
            DT_CENTER | DT_SINGLELINE | DT_VCENTER,
        );
        add_hit(st, HIT_CANCEL_SEND, cx2 - px(52, dpi), prog_y + px(2, dpi), cx2 + px(2, dpi), prog_y + px(28, dpi));
        let mut ty = prog_y + px(30, dpi);
        for t in tasks.iter().take(task_show) {
            let pct = if t.total > 0 {
                ((t.written as f64 / t.total as f64) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            let action = if t.outgoing { "发送到" } else { "接收自" };
            let speed = if t.speed_kb > 0 { t.speed_kb as f64 / 1024.0 } else { 0.0 };
            text(
                hdc,
                st.fonts.small,
                pal.main,
                rc(x0 + px(12, dpi), ty, x1 - px(190, dpi), ty + px(22, dpi)),
                &format!("{action} {}", t.target),
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            text(
                hdc,
                st.fonts.small,
                pal.sub,
                rc(x1 - px(200, dpi), ty, x1 - px(12, dpi), ty + px(22, dpi)),
                &format!("{pct:.0}% · {:.1}/{:.1} MB · {:.1} MB/s", t.written as f64 / 1_048_576.0, t.total as f64 / 1_048_576.0, speed),
                DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            let bw = (x1 - x0) - px(24, dpi);
            let bx = x0 + px(12, dpi);
            let by = ty + px(24, dpi);
            fill(hdc, bx, by, bx + bw, by + px(3, dpi), pal.line);
            let fw = (bw as f64 * pct / 100.0) as i32;
            if fw > 0 {
                fill(hdc, bx, by, bx + fw, by + px(3, dpi), pal.accent);
            }
            ty += px(30, dpi);
        }
    }
    let device_bottom = if prog_h > 0 { prog_y - px(10, dpi) } else { bar_y - px(10, dpi) };

    // device section
    if device_bottom > y + px(100, dpi) {
        let view = peers::view();
        let selected = &view.selected;
        let sel_count = selected.iter().filter(|p| peers::online(p)).count() as u32;
        text(
            hdc,
            st.fonts.h2,
            pal.main,
            rc(x0, y, x0 + px(240, dpi), y + px(26, dpi)),
            "发送到",
            DT_LEFT | DT_SINGLELINE | DT_VCENTER,
        );
        let rescan_w = px(86, dpi);
        draw_button(
            st, hdc, HIT_RESCAN_MAIN, x1 - rescan_w, y - px(2, dpi), x1, y + px(28, dpi),
            "重新扫描", false, true, pal, st.fonts.small,
        );
        let cards_top = y + px(32, dpi);
        let cols = 3i32;
        let gap = px(10, dpi);
        let cw = (x1 - x0 - gap * (cols - 1)).max(px(120, dpi)) / cols;
        let ch = px(58, dpi);
        let avail_h = device_bottom - cards_top;
        let rows_fit = ((avail_h + gap) / (ch + gap)).max(1);
        let max_cards = (rows_fit * cols) as usize;
        if view.peers.is_empty() {
            round_card(hdc, x0, cards_top, x1, (cards_top + px(62, dpi)).min(device_bottom), px(10, dpi), pal.surface_alt, pal.border);
            text(
                hdc,
                st.fonts.body,
                pal.main,
                rc(x0 + px(14, dpi), cards_top + px(8, dpi), x1 - px(14, dpi), cards_top + px(32, dpi)),
                "未发现附近的设备",
                DT_LEFT | DT_SINGLELINE | DT_VCENTER,
            );
            text(
                hdc,
                st.fonts.small,
                pal.sub,
                rc(x0 + px(14, dpi), cards_top + px(32, dpi), x1 - px(14, dpi), cards_top + px(56, dpi)),
                "手机 / 平板打开「华为分享」并保持亮屏，与本机连接同一个 Wi-Fi",
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        } else {
            for (i, peer) in view.peers.iter().enumerate().take(max_cards) {
                let col = i as i32 % cols;
                let row = i as i32 / cols;
                let cx1 = x0 + col * (cw + gap);
                let cy1 = cards_top + row * (ch + gap);
                let cx2 = cx1 + cw;
                let cy2 = cy1 + ch;
                let id = HIT_PEER_BASE + i as u32;
                let online = peers::online(peer);
                let is_sel = selected.iter().any(|p| p.host == peer.host);
                let hovered = st.hover == id && online;
                let (cfill, cborder) = if is_sel {
                    (pal.accent_soft, pal.accent)
                } else if hovered {
                    (pal.hover, pal.accent)
                } else {
                    (pal.surface, pal.border)
                };
                round_card(hdc, cx1, cy1, cx2, cy2, px(10, dpi), cfill, cborder);
                let name_color = if online { pal.main } else { pal.hint };
                text(
                    hdc,
                    st.fonts.body,
                    name_color,
                    rc(cx1 + px(12, dpi), cy1 + px(5, dpi), cx2 - px(34, dpi), cy1 + px(29, dpi)),
                    &peer.name,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                );
                let kind = match peer.kind.as_str() {
                    "phone" => "手机",
                    "tablet" => "平板",
                    "computer" => "电脑",
                    _ => "设备",
                };
                let status = if online { "在线" } else { "离线" };
                if online {
                    crate::ui::draw::circle(hdc, cx1 + px(16, dpi), cy1 + px(41, dpi), px(3, dpi), pal.success);
                }
                text(
                    hdc,
                    st.fonts.small,
                    if online { pal.sub } else { pal.hint },
                    rc(cx1 + px(if online { 24 } else { 12 }, dpi), cy1 + px(30, dpi), cx2 - px(34, dpi), cy1 + px(52, dpi)),
                    &format!("{kind} · {status}"),
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                );
                draw_check(st, hdc, id, cx2 - px(20, dpi), (cy1 + cy2) / 2, is_sel, online, pal);
                if online {
                    add_hit(st, id, cx1, cy1, cx2, cy2);
                }
            }
            if view.peers.len() > max_cards {
                text(
                    hdc,
                    st.fonts.small,
                    pal.hint,
                    rc(x0, device_bottom - px(18, dpi), x1, device_bottom),
                    &format!("还有 {} 台设备，可在「设备」页查看", view.peers.len() - max_cards),
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER,
                );
            }
        }

        // send bar
        fill(hdc, x0, bar_y - px(2, dpi), x1, bar_y - px(1, dpi), pal.line);
        let (msg, col) = if let Some((text_msg, err, until)) = &st.toast {
            if Instant::now() < *until {
                (text_msg.clone(), if *err { pal.error } else { pal.success })
            } else {
                (format!("已选 {sel_count} 台设备 · {} 项文件", st.files.len()), pal.sub)
            }
        } else {
            (format!("已选 {sel_count} 台设备 · {} 项文件", st.files.len()), pal.sub)
        };
        text(
            hdc,
            st.fonts.small,
            col,
            rc(x0, bar_y, x1 - px(142, dpi), bar_y + bar_h),
            &msg,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
        );
        let enabled = !st.files.is_empty() && sel_count > 0;
        draw_button(st, hdc, HIT_SEND, x1 - px(128, dpi), bar_y, x1, bar_y + bar_h, "发送", true, enabled, pal, st.fonts.h2);
    }
}

// ---------------------------------------------------------------- devices page

unsafe fn paint_devices(st: &mut State, hdc: HDC, x0: i32, y0: i32, x1: i32, y1: i32, pal: Palette) {
    let dpi = st.dpi;
    let view = peers::view();
    let rescan_w = px(94, dpi);
    draw_button(
        st, hdc, HIT_RESCAN_MAIN, x1 - rescan_w, y0, x1, y0 + px(32, dpi),
        "重新扫描", false, true, pal, st.fonts.small,
    );
    text(
        hdc,
        st.fonts.small,
        pal.sub,
        rc(x0, y0, x1 - rescan_w - px(12, dpi), y0 + px(32, dpi)),
        &format!("共发现 {} 台设备 · 点击设备切换发送目标", view.peers.len()),
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );

    let card_top = y0 + px(44, dpi);
    let card_bottom = y1 - px(28, dpi);
    round_card(hdc, x0, card_top, x1, card_bottom, px(12, dpi), pal.surface, pal.border);
    if view.peers.is_empty() {
        let cx = (x0 + x1) / 2;
        let cy = (card_top + card_bottom) / 2;
        crate::ui::draw::circle(hdc, cx, cy - px(44, dpi), px(26, dpi), pal.accent_soft);
        text(
            hdc,
            st.fonts.h2,
            pal.accent,
            rc(cx - px(26, dpi), cy - px(70, dpi), cx + px(26, dpi), cy - px(18, dpi)),
            "机",
            DT_CENTER | DT_SINGLELINE | DT_VCENTER,
        );
        text(
            hdc,
            st.fonts.h2,
            pal.main,
            rc(x0, cy - px(10, dpi), x1, cy + px(14, dpi)),
            "未发现附近的设备",
            DT_CENTER | DT_SINGLELINE | DT_VCENTER,
        );
        text(
            hdc,
            st.fonts.small,
            pal.sub,
            rc(x0 + px(20, dpi), cy + px(16, dpi), x1 - px(20, dpi), cy + px(74, dpi)),
            "① 手机 / 平板打开「华为分享」并保持亮屏\n② 确认与本机连接同一个 Wi-Fi\n③ 点右上角「重新扫描」",
            DT_CENTER | DT_WORDBREAK,
        );
    } else {
        let row_h = px(64, dpi);
        let header_h = px(30, dpi);
        let visible = ((card_bottom - card_top - header_h - px(8, dpi)) / row_h).max(1) as usize;
        let mut ry = card_top + px(6, dpi);
        for (i, peer) in view.peers.iter().enumerate().take(visible) {
            let id = HIT_DEVICE_BASE + i as u32;
            let online = peers::online(peer);
            let is_sel = view.selected.iter().any(|p| p.host == peer.host);
            let hovered = st.hover == id && online;
            if hovered {
                crate::ui::draw::round_fill(hdc, x0 + px(6, dpi), ry, x1 - px(6, dpi), ry + row_h - px(2, dpi), px(8, dpi), pal.hover);
            }
            if i > 0 {
                fill(hdc, x0 + px(16, dpi), ry, x1 - px(16, dpi), ry + 1, pal.line);
            }
            let ty = ry + (row_h - px(36, dpi)) / 2;
            crate::ui::draw::round_fill(hdc, x0 + px(16, dpi), ty, x0 + px(52, dpi), ty + px(36, dpi), px(8, dpi), pal.accent_soft);
            let kind_char = match peer.kind.as_str() {
                "phone" => "手",
                "tablet" => "平",
                "computer" => "脑",
                _ => "设",
            };
            text(
                hdc,
                st.fonts.body,
                pal.accent,
                rc(x0 + px(16, dpi), ty, x0 + px(52, dpi), ty + px(36, dpi)),
                kind_char,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
            text(
                hdc,
                st.fonts.h2,
                if online { pal.main } else { pal.hint },
                rc(x0 + px(64, dpi), ry + px(8, dpi), x1 - px(190, dpi), ry + px(32, dpi)),
                &peer.name,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            let kind = match peer.kind.as_str() {
                "phone" => "手机",
                "tablet" => "平板",
                "computer" => "电脑",
                _ => "设备",
            };
            let refused = peers::verdict(&peer.host) == Some(peers::Verdict::Closed);
            let status = if !online { "离线" } else if refused { "上次被拒" } else { "在线" };
            text(
                hdc,
                st.fonts.small,
                pal.sub,
                rc(x0 + px(64, dpi), ry + px(32, dpi), x1 - px(190, dpi), ry + px(54, dpi)),
                &format!("{kind} · {} · {status}", peer.host),
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            let dot_col = if online { pal.success } else { pal.hint };
            crate::ui::draw::circle(hdc, x1 - px(182, dpi), ry + row_h / 2, px(3, dpi), dot_col);
            let target_label = if is_sel { "已选为目标" } else { "设为发送目标" };
            text(
                hdc,
                st.fonts.small,
                if online { if is_sel { pal.accent } else { pal.sub } } else { pal.hint },
                rc(x1 - px(166, dpi), ry, x1 - px(40, dpi), ry + row_h),
                target_label,
                DT_RIGHT | DT_SINGLELINE | DT_VCENTER,
            );
            draw_check(st, hdc, id, x1 - px(26, dpi), ry + row_h / 2, is_sel, online, pal);
            if online {
                add_hit(st, id, x0 + px(4, dpi), ry, x1 - px(4, dpi), ry + row_h - px(2, dpi));
            }
            ry += row_h;
        }
        if view.peers.len() > visible {
            text(
                hdc,
                st.fonts.small,
                pal.hint,
                rc(x0, card_bottom - px(24, dpi), x1, card_bottom - px(4, dpi)),
                &format!("还有 {} 台设备未显示（列表已按在线优先排序）", view.peers.len() - visible),
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
        }
    }
    text(
        hdc,
        st.fonts.small,
        pal.hint,
        rc(x0, y1 - px(22, dpi), x1, y1),
        "未选目标时，右键资源管理器中的文件也能直接发送到这里",
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
}

// ---------------------------------------------------------------- history page

unsafe fn paint_history(st: &mut State, hdc: HDC, x0: i32, y0: i32, x1: i32, y1: i32, pal: Palette) {
    let dpi = st.dpi;
    // filters
    let labels = [("全部", HIT_FILTER_ALL, 0u8), ("发送", HIT_FILTER_SEND, 1), ("接收", HIT_FILTER_RECV, 2)];
    let mut fx = x0;
    let fw = px(66, dpi);
    let fh = px(30, dpi);
    for (label, id, value) in labels {
        let active = st.hist_filter == value;
        let hovered = st.hover == id;
        let (bg, fg, stroke) = if active {
            (pal.accent_soft, pal.accent, pal.accent)
        } else if hovered {
            (pal.hover, pal.main, pal.border)
        } else {
            (pal.surface, pal.sub, pal.border)
        };
        round_card(hdc, fx, y0, fx + fw, y0 + fh, px(8, dpi), bg, stroke);
        text(
            hdc,
            st.fonts.small,
            fg,
            rc(fx, y0, fx + fw, y0 + fh),
            label,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER,
        );
        add_hit(st, id, fx, y0, fx + fw, y0 + fh);
        fx += fw + px(8, dpi);
    }
    let log_w = px(104, dpi);
    draw_button(
        st, hdc, HIT_OPEN_LOG, x1 - log_w, y0, x1, y0 + fh, "打开日志文件", false, true, pal, st.fonts.small,
    );

    let card_top = y0 + px(44, dpi);
    let card_bottom = y1;
    round_card(hdc, x0, card_top, x1, card_bottom, px(12, dpi), pal.surface, pal.border);

    let filtered: Vec<&history::Row> = st
        .history
        .iter()
        .filter(|r| match st.hist_filter {
            1 => r.is_send,
            2 => !r.is_send,
            _ => true,
        })
        .collect();

    let header_h = px(34, dpi);
    let row_h = px(38, dpi);
    let visible = ((card_bottom - card_top - header_h - px(4, dpi)) / row_h).max(1) as usize;
    let max_scroll = filtered.len().saturating_sub(visible) as i32;
    if st.hist_scroll > max_scroll {
        st.hist_scroll = max_scroll;
    }
    if st.hist_scroll < 0 {
        st.hist_scroll = 0;
    }

    let ix1 = x0 + px(14, dpi);
    let ix2 = x1 - px(22, dpi);
    let iw = ix2 - ix1;
    let cols = [
        ("时间", 0.22f32),
        ("方向", 0.08),
        ("设备", 0.21),
        ("结果", 0.09),
        ("大小", 0.11),
        ("速度", 0.12),
        ("文件", 0.17),
    ];
    let mut col_x = [0i32; 8];
    col_x[0] = ix1;
    for i in 0..cols.len() {
        col_x[i + 1] = col_x[i] + (iw as f32 * cols[i].1) as i32;
    }

    let hy = card_top + px(4, dpi);
    fill(hdc, ix1, hy, ix2, hy + header_h, pal.surface_alt);
    for (i, (name, _)) in cols.iter().enumerate() {
        text(
            hdc,
            st.fonts.small,
            pal.sub,
            rc(col_x[i] + px(4, dpi), hy, col_x[i + 1] - px(4, dpi), hy + header_h),
            name,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
        );
    }

    let rows_top = hy + header_h;
    if filtered.is_empty() {
        text(
            hdc,
            st.fonts.body,
            pal.hint,
            rc(x0 + px(16, dpi), rows_top + px(40, dpi), x1 - px(16, dpi), rows_top + px(120, dpi)),
            if st.history.is_empty() {
                "还没有传输记录\n收发文件后会自动记录在这里"
            } else {
                "当前筛选条件下没有记录"
            },
            DT_CENTER | DT_WORDBREAK,
        );
    } else {
        let scroll = st.hist_scroll.max(0) as usize;
        for (row_idx, row) in filtered.iter().skip(scroll).take(visible).enumerate() {
            let ry = rows_top + row_idx as i32 * row_h;
            if row_idx > 0 {
                fill(hdc, ix1, ry, ix2, ry + 1, pal.line);
            }
            let cells = [&row.time, &row.dir, &row.peer, &row.result, &row.size, &row.speed, &row.files];
            for (i, val) in cells.iter().enumerate() {
                let color = match i {
                    1 => if row.is_send { pal.accent } else { pal.success },
                    3 => if row.ok { pal.success } else { pal.error },
                    6 => pal.main,
                    _ => pal.main,
                };
                let color = if i == 0 || i == 4 || i == 5 { pal.sub } else { color };
                text(
                    hdc,
                    st.fonts.small,
                    color,
                    rc(col_x[i] + px(4, dpi), ry, col_x[i + 1] - px(4, dpi), ry + row_h),
                    val,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                );
            }
        }
        if filtered.len() > visible {
            let track_x = x1 - px(10, dpi);
            let track_y = rows_top + px(4, dpi);
            let track_h = (card_bottom - px(10, dpi) - track_y).max(10);
            crate::ui::draw::round_fill(hdc, track_x, track_y, track_x + px(4, dpi), track_y + track_h, px(4, dpi), pal.line);
            let thumb_h = ((visible as f32 / filtered.len() as f32) * track_h as f32).max(px(24, dpi) as f32) as i32;
            let range = max_scroll.max(1) as f32;
            let thumb_y = track_y + ((st.hist_scroll as f32 / range) * (track_h - thumb_h).max(0) as f32) as i32;
            crate::ui::draw::round_fill(hdc, track_x, thumb_y, track_x + px(4, dpi), thumb_y + thumb_h, px(4, dpi), pal.sub);
        }
    }
    fill(hdc, x0 + 1, card_bottom - 1, x1 - 1, card_bottom, pal.border);
}

// ---------------------------------------------------------------- settings page

unsafe fn paint_settings(st: &mut State, hdc: HDC, x0: i32, y0: i32, x1: i32, y1: i32, pal: Palette) {
    let dpi = st.dpi;
    let _ = y1;
    let pad = px(16, dpi);
    let row_h = px(58, dpi);
    let card_pad = px(6, dpi);
    let mut y = y0;

    // receive card
    let card1 = row_h * 2 + card_pad * 2;
    round_card(hdc, x0, y, x1, y + card1, px(12, dpi), pal.surface, pal.border);
    let dest = crate::config::current();
    text(hdc, st.fonts.body, pal.main, rc(x0 + pad, y + card_pad, x1 - pad - px(86, dpi), y + card_pad + px(26, dpi)), "接收文件夹", DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    text(hdc, st.fonts.small, pal.sub, rc(x0 + pad, y + card_pad + px(26, dpi), x1 - pad - px(86, dpi), y + card_pad + px(50, dpi)), &dest.display().to_string(), DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    draw_button(st, hdc, HIT_PICK_DIR, x1 - pad - px(72, dpi), y + card_pad + px(14, dpi), x1 - pad, y + card_pad + px(44, dpi), "更改…", false, true, pal, st.fonts.small);
    let div_y = y + card_pad + row_h;
    fill(hdc, x0 + pad, div_y, x1 - pad, div_y + 1, pal.line);
    let row2 = div_y + 1;
    text(hdc, st.fonts.body, pal.main, rc(x0 + pad, row2 + px(6, dpi), x1 - pad - px(140, dpi), row2 + px(28, dpi)), "自动接收", DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    text(hdc, st.fonts.small, pal.sub, rc(x0 + pad, row2 + px(28, dpi), x1 - pad - px(140, dpi), row2 + px(52, dpi)), "同网段设备发来的文件直接保存，不再弹确认框", DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    let auto_on = crate::config::auto_accept();
    draw_toggle(st, hdc, HIT_TOGGLE_AUTO, x1 - pad, row2 + row_h / 2, auto_on, pal);
    add_hit(st, HIT_TOGGLE_AUTO, x0 + px(4, dpi), row2, x1 - px(4, dpi), row2 + row_h);
    y += card1 + px(14, dpi);

    // system card
    let card2 = row_h * 3 + card_pad * 2;
    round_card(hdc, x0, y, x1, y + card2, px(12, dpi), pal.surface, pal.border);
    let r1 = y + card_pad;
    let startup_on = crate::autostart::is_enabled();
    let startup_hover = st.hover == HIT_TOGGLE_STARTUP;
    if startup_hover {
        crate::ui::draw::round_fill(hdc, x0 + px(4, dpi), r1, x1 - px(4, dpi), r1 + row_h, px(8, dpi), pal.hover);
    }
    text(hdc, st.fonts.body, pal.main, rc(x0 + pad, r1 + px(6, dpi), x1 - pad - px(140, dpi), r1 + px(28, dpi)), "开机自启动", DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    text(hdc, st.fonts.small, pal.sub, rc(x0 + pad, r1 + px(28, dpi), x1 - pad - px(140, dpi), r1 + px(52, dpi)), "登录 Windows 后自动在托盘运行", DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    draw_toggle(st, hdc, HIT_TOGGLE_STARTUP, x1 - pad, r1 + row_h / 2, startup_on, pal);
    add_hit(st, HIT_TOGGLE_STARTUP, x0 + px(4, dpi), r1, x1 - px(4, dpi), r1 + row_h);
    let div2 = r1 + row_h;
    fill(hdc, x0 + pad, div2, x1 - pad, div2 + 1, pal.line);
    let r2 = div2 + 1;
    let menu_on = crate::shellmenu::is_installed();
    let menu_hover = st.hover == HIT_TOGGLE_MENU;
    if menu_hover {
        crate::ui::draw::round_fill(hdc, x0 + px(4, dpi), r2, x1 - px(4, dpi), r2 + row_h, px(8, dpi), pal.hover);
    }
    text(hdc, st.fonts.body, pal.main, rc(x0 + pad, r2 + px(6, dpi), x1 - pad - px(140, dpi), r2 + px(28, dpi)), "资源管理器右键发送", DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    text(hdc, st.fonts.small, pal.sub, rc(x0 + pad, r2 + px(28, dpi), x1 - pad - px(140, dpi), r2 + px(52, dpi)), "右键文件或文件夹 →「用 HiShare 发送」", DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    draw_toggle(st, hdc, HIT_TOGGLE_MENU, x1 - pad, r2 + row_h / 2, menu_on, pal);
    add_hit(st, HIT_TOGGLE_MENU, x0 + px(4, dpi), r2, x1 - px(4, dpi), r2 + row_h);
    let div3 = r2 + row_h;
    fill(hdc, x0 + pad, div3, x1 - pad, div3 + 1, pal.line);
    let r3 = div3 + 1;
    let drop_on = crate::config::bool_value("drop_on_start", false);
    let drop_hover = st.hover == HIT_TOGGLE_DROP;
    if drop_hover {
        crate::ui::draw::round_fill(hdc, x0 + px(4, dpi), r3, x1 - px(4, dpi), r3 + row_h, px(8, dpi), pal.hover);
    }
    text(hdc, st.fonts.body, pal.main, rc(x0 + pad, r3 + px(6, dpi), x1 - pad - px(140, dpi), r3 + px(28, dpi)), "启动时显示投递浮窗", DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    text(hdc, st.fonts.small, pal.sub, rc(x0 + pad, r3 + px(28, dpi), x1 - pad - px(140, dpi), r3 + px(52, dpi)), "启动后在桌面右上角显示拖拽浮窗；托盘菜单可随时开关", DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    draw_toggle(st, hdc, HIT_TOGGLE_DROP, x1 - pad, r3 + row_h / 2, drop_on, pal);
    add_hit(st, HIT_TOGGLE_DROP, x0 + px(4, dpi), r3, x1 - px(4, dpi), r3 + row_h);
    y += card2 + px(14, dpi);

    // appearance
    let theme_card = row_h + card_pad * 2;
    round_card(hdc, x0, y, x1, y + theme_card, px(12, dpi), pal.surface, pal.border);
    let tr = y + card_pad;
    text(hdc, st.fonts.body, pal.main, rc(x0 + pad, tr + px(6, dpi), x0 + px(230, dpi), tr + px(28, dpi)), "主题", DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    text(hdc, st.fonts.small, pal.sub, rc(x0 + pad, tr + px(28, dpi), x0 + px(230, dpi), tr + px(52, dpi)), "跟随系统变化实时切换", DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    let seg_w = px(74, dpi);
    let seg_h = px(30, dpi);
    let seg_gap = px(6, dpi);
    let seg_total = seg_w * 3 + seg_gap * 2;
    let mut sx = x1 - pad - seg_total;
    let mode = theme::mode();
    for (label, id, m) in [("跟随系统", HIT_THEME_SYS, 0u8), ("浅色", HIT_THEME_LIGHT, 1), ("深色", HIT_THEME_DARK, 2)] {
        let active = mode == m;
        let hovered = st.hover == id;
        let (bg, fg, stroke) = if active {
            (pal.accent_soft, pal.accent, pal.accent)
        } else if hovered {
            (pal.hover, pal.main, pal.border)
        } else {
            (pal.surface_alt, pal.sub, pal.border)
        };
        round_card(hdc, sx, tr + (row_h - seg_h) / 2, sx + seg_w, tr + (row_h + seg_h) / 2, px(7, dpi), bg, stroke);
        text(hdc, st.fonts.small, fg, rc(sx, tr, sx + seg_w, tr + row_h), label, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
        add_hit(st, id, sx, tr, sx + seg_w, tr + row_h);
        sx += seg_w + seg_gap;
    }
    y += theme_card + px(14, dpi);

    // about
    let about_card = row_h + px(18, dpi) + card_pad * 2;
    round_card(hdc, x0, y, x1, y + about_card, px(12, dpi), pal.surface, pal.border);
    let ar = y + card_pad;
    let btn_w = px(104, dpi);
    let btn_h = px(30, dpi);
    draw_button(st, hdc, HIT_OPEN_DIR, x1 - pad - btn_w, ar + px(8, dpi), x1 - pad, ar + px(8, dpi) + btn_h, "打开接收文件夹", false, true, pal, st.fonts.small);
    draw_button(st, hdc, HIT_OPEN_DATA, x1 - pad - btn_w, ar + px(44, dpi), x1 - pad, ar + px(44, dpi) + btn_h, "打开数据目录", false, true, pal, st.fonts.small);
    text(hdc, st.fonts.body, pal.main, rc(x0 + pad, ar + px(4, dpi), x1 - pad - btn_w - px(12, dpi), ar + px(26, dpi)), &format!("HiShare v{}", env!("CARGO_PKG_VERSION")), DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    let ctx = format!("设备名 {} · 本机 {}", crate::tray::device_name(), crate::net::text());
    text(hdc, st.fonts.small, pal.sub, rc(x0 + pad, ar + px(28, dpi), x1 - pad - btn_w - px(12, dpi), ar + px(50, dpi)), &ctx, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    text(hdc, st.fonts.small, pal.hint, rc(x0 + pad, ar + px(50, dpi), x1 - pad - btn_w - px(12, dpi), ar + px(72, dpi)), "PolyForm Noncommercial 1.0.0 · 制作者 LCH", DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
}

// ---------------------------------------------------------------- actions

fn open_folder(path: &str) {
    if path.is_empty() {
        return;
    }
    unsafe {
        let op = wide("open");
        let p = wide(path);
        ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), p.as_ptr(), std::ptr::null(), std::ptr::null(), 1);
    }
}

fn toggle_peer_at(index: usize, list_kind: u8) {
    let view = peers::view();
    let Some(peer) = view.peers.get(index).cloned() else { return };
    let st_ptr = MAIN_HWND.load(Ordering::Relaxed) as HWND;
    if !peers::online(&peer) {
        if !st_ptr.is_null() {
            unsafe {
                let st = &mut *state_of(st_ptr);
                st.set_toast("设备当前离线，请在手机上打开「华为分享」并保持亮屏", true);
                invalidate(st_ptr);
            }
        }
        return;
    }
    let on = peers::toggle_target(&peer);
    crate::tray::refresh_tooltip();
    if !st_ptr.is_null() {
        unsafe {
            let st = &mut *state_of(st_ptr);
            st.set_toast(format!("{}「{}」", if on { "已选择" } else { "已取消" }, peer.name), false);
            invalidate(st_ptr);
            let _ = list_kind;
        }
    }
}

fn should_close_after_send(external: bool, dispatched: usize) -> bool {
    external && dispatched > 0
}

fn send_current(hwnd: HWND) {
    let should_close = unsafe {
        let st = &mut *state_of(hwnd);
        let targets: Vec<PeerInfo> = peers::selected().into_iter().filter(peers::online).collect();
        if st.files.is_empty() {
            st.set_toast("请先添加要发送的文件或文件夹", true);
            invalidate(hwnd);
            return;
        }
        if targets.is_empty() {
            st.set_toast("请先选择至少一台在线设备", true);
            invalidate(hwnd);
            return;
        }
        let files = st.files.clone();
        let mut ok = 0usize;
        let mut err: Option<String> = None;
        for peer in targets {
            match crate::dispatch::send_to(peer, files.clone(), crate::tray::device_name()) {
                Ok(_) => ok += 1,
                Err(e) => err = Some(e),
            }
        }
        if ok > 0 {
            st.files.clear();
            let close = should_close_after_send(st.auto_close_after_send, ok);
            st.auto_close_after_send = false;
            if close {
                true
            } else {
                st.set_toast(format!("已开始发送到 {ok} 台设备"), false);
                invalidate(hwnd);
                false
            }
        } else {
            if let Some(e) = err {
                st.set_toast(e, true);
            }
            invalidate(hwnd);
            false
        }
    };
    if should_close {
        hide_main();
    }
}

fn after_send_cancel(hwnd: HWND) {
    crate::outbound::request_cancel_send();
    unsafe {
        let st = &mut *state_of(hwnd);
        st.set_toast("正在取消当前传输…", false);
        invalidate(hwnd);
    }
}

fn choose_dir_action(hwnd: HWND) {
    unsafe {
        crate::tray::choose_dir(hwnd);
    }
    crate::tray::refresh_tooltip();
    unsafe {
        if let Some(st) = state_of(hwnd).as_mut() {
            st.set_toast("接收文件夹已更新", false);
            invalidate(hwnd);
        }
    }
}

fn run_action(hwnd: HWND, id: u32) {
    match id {
        HIT_MIN => unsafe {
            ShowWindow(hwnd, SW_MINIMIZE);
        },
        HIT_MAX => unsafe {
            ShowWindow(hwnd, if IsZoomed(hwnd) != 0 { SW_RESTORE } else { SW_MAXIMIZE });
        },
        HIT_CLOSE => hide_main(),
        id if id >= HIT_NAV_BASE && id < HIT_NAV_BASE + 4 => unsafe {
            let st = &mut *state_of(hwnd);
            st.page = (id - HIT_NAV_BASE) as u8;
            st.hover = 0;
            if st.page == PAGE_HISTORY {
                refresh_history_if_changed(st);
            }
            st.sig = signature(st);
            invalidate(hwnd);
        },
        HIT_ADD_FILES => {
            let files = unsafe { crate::tray::pick_files(hwnd) };
            unsafe {
                if let Some(st) = state_of(hwnd).as_mut() {
                    add_files(st, files);
                    invalidate(hwnd);
                }
            }
        }
        HIT_ADD_FOLDER => {
            if let Some(dir) = unsafe { crate::tray::pick_folder(hwnd) } {
                unsafe {
                    if let Some(st) = state_of(hwnd).as_mut() {
                        add_files(st, vec![dir]);
                        invalidate(hwnd);
                    }
                }
            }
        }
        HIT_CLEAR_FILES => unsafe {
            let st = &mut *state_of(hwnd);
            st.files.clear();
            st.auto_close_after_send = false;
            st.set_toast("已清空待发送列表", false);
            invalidate(hwnd);
        },
        HIT_SEND => send_current(hwnd),
        HIT_RESCAN_MAIN => unsafe {
            let removed = peers::prune_offline();
            crate::discovery::request_scan();
            let st = &mut *state_of(hwnd);
            st.set_toast(if removed > 0 { format!("已清除 {removed} 台离线设备，正在重新扫描…") } else { "正在重新扫描局域网…".to_string() }, false);
            st.sig = signature(st);
            invalidate(hwnd);
        },
        HIT_CANCEL_SEND => after_send_cancel(hwnd),
        id if id >= HIT_REMOVE_BASE && id < HIT_REMOVE_BASE + 3 => unsafe {
            let st = &mut *state_of(hwnd);
            let i = (id - HIT_REMOVE_BASE) as usize;
            if i < st.files.len() {
                st.files.remove(i);
                if st.files.is_empty() {
                    st.auto_close_after_send = false;
                    st.set_toast("已移除全部文件", false);
                }
                invalidate(hwnd);
            }
        },
        id if id >= HIT_PEER_BASE && id < HIT_PEER_BASE + 64 => toggle_peer_at((id - HIT_PEER_BASE) as usize, 0),
        id if id >= HIT_DEVICE_BASE && id < HIT_DEVICE_BASE + 64 => toggle_peer_at((id - HIT_DEVICE_BASE) as usize, 1),
        HIT_FILTER_ALL | HIT_FILTER_SEND | HIT_FILTER_RECV => unsafe {
            let st = &mut *state_of(hwnd);
            st.hist_filter = match id {
                HIT_FILTER_SEND => 1,
                HIT_FILTER_RECV => 2,
                _ => 0,
            };
            st.hist_scroll = 0;
            st.sig = signature(st);
            invalidate(hwnd);
        },
        HIT_OPEN_LOG => {
            let path = crate::history::log_file();
            if path.exists() {
                open_folder(&path.display().to_string());
            } else {
                unsafe {
                    let st = &mut *state_of(hwnd);
                    st.set_toast("还没有传输记录", true);
                    invalidate(hwnd);
                }
            }
        }
        HIT_PICK_DIR => choose_dir_action(hwnd),
        HIT_TOGGLE_AUTO => unsafe {
            let next = !crate::config::auto_accept();
            let st = &mut *state_of(hwnd);
            match crate::config::set_auto_accept(next) {
                Ok(()) => st.set_toast(if next { "已开启自动接收" } else { "已关闭自动接收" }, false),
                Err(e) => st.set_toast(format!("保存设置失败：{e}"), true),
            }
            st.sig = signature(st);
            invalidate(hwnd);
        },
        HIT_TOGGLE_STARTUP => unsafe {
            let st = &mut *state_of(hwnd);
            match crate::autostart::toggle() {
                Ok(true) => st.set_toast("已开启开机自启动", false),
                Ok(false) => st.set_toast("已关闭开机自启动", false),
                Err(e) => st.set_toast(format!("设置开机自启动失败：{e}"), true),
            }
            st.sig = signature(st);
            invalidate(hwnd);
        },
        HIT_TOGGLE_MENU => unsafe {
            let next = !crate::shellmenu::is_installed();
            let st = &mut *state_of(hwnd);
            match crate::shellmenu::set_enabled(next) {
                Ok(()) => st.set_toast(if next { "已添加到资源管理器右键菜单" } else { "已移除右键菜单项" }, false),
                Err(e) => st.set_toast(e, true),
            }
            st.sig = signature(st);
            invalidate(hwnd);
        },
        HIT_THEME_SYS | HIT_THEME_LIGHT | HIT_THEME_DARK => unsafe {
            let mode = match id {
                HIT_THEME_LIGHT => 1,
                HIT_THEME_DARK => 2,
                _ => 0,
            };
            if let Err(e) = theme::set_mode(mode) {
                let st = &mut *state_of(hwnd);
                st.set_toast(format!("保存主题设置失败：{e}"), true);
            }
            apply_window_theme(hwnd);
            invalidate(hwnd);
        },
        HIT_TOGGLE_DROP => unsafe {
            let next = !crate::config::bool_value("drop_on_start", false);
            let st = &mut *state_of(hwnd);
            match crate::config::set_bool("drop_on_start", next) {
                Ok(()) => st.set_toast(
                    if next {
                        "已开启：下次启动显示投递浮窗"
                    } else {
                        "已关闭：下次启动不再自动显示投递浮窗"
                    },
                    false,
                ),
                Err(e) => st.set_toast(format!("保存设置失败：{e}"), true),
            }
            st.sig = signature(st);
            invalidate(hwnd);
        },
        HIT_OPEN_DIR => {
            let dest = crate::config::current();
            let _ = std::fs::create_dir_all(&dest);
            open_folder(&dest.display().to_string());
        }
        HIT_OPEN_DATA => open_folder(&crate::store::home().display().to_string()),
        _ => {}
    }
}

// ---------------------------------------------------------------- window proc

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let dpi = GetDpiForWindow(hwnd).max(96) as i32;
            let fonts = Fonts::new(dpi);
            let mut st = Box::new(State {
                hwnd,
                page: PAGE_SEND,
                dpi,
                w: 0,
                h: 0,
                files: Vec::new(),
                drag_over: false,
                hover: 0,
                press: 0,
                hits: Vec::new(),
                history: Vec::new(),
                hist_stamp: None,
                hist_filter: 0,
                hist_scroll: 0,
                fonts,
                timer_on: false,
                sig: 0,
                toast: None,
                auto_close_after_send: false,
            });
            let mut rect: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rect);
            st.w = rect.right;
            st.h = rect.bottom;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(st) as isize);
            DragAcceptFiles(hwnd, 1);
            apply_window_theme(hwnd);
            0
        }
        WM_SIZE => {
            let st = &mut *state_of(hwnd);
            st.w = (lparam & 0xFFFF) as i32;
            st.h = ((lparam >> 16) & 0xFFFF) as i32;
            invalidate(hwnd);
            0
        }
        WM_DPICHANGED => {
            let st = &mut *state_of(hwnd);
            let dpi = ((wparam >> 16) & 0xFFFF) as i32;
            if dpi >= 96 {
                st.dpi = dpi;
                st.fonts = Fonts::new(dpi);
            }
            let suggested = lparam as *const RECT;
            if !suggested.is_null() {
                let r = *suggested;
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            invalidate(hwnd);
            0
        }
        WM_GETMINMAXINFO => {
            let st_ptr = state_of(hwnd);
            if st_ptr.is_null() {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            let st = &*st_ptr;
            let mmi = lparam as *mut MINMAXINFO;
            if !mmi.is_null() {
                let dpi = st.dpi;
                (*mmi).ptMinTrackSize.x = px(780, dpi);
                (*mmi).ptMinTrackSize.y = px(620, dpi);
                let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(mon, &mut mi) != 0 {
                    (*mmi).ptMaxPosition.x = mi.rcWork.left - mi.rcMonitor.left;
                    (*mmi).ptMaxPosition.y = mi.rcWork.top - mi.rcMonitor.top;
                    (*mmi).ptMaxSize.x = mi.rcWork.right - mi.rcWork.left;
                    (*mmi).ptMaxSize.y = mi.rcWork.bottom - mi.rcWork.top;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCCALCSIZE => {
            if wparam != 0 {
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_NCACTIVATE => 1,
        WM_NCHITTEST => {
            let st_ptr = state_of(hwnd);
            if st_ptr.is_null() {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            let st = &*st_ptr;
            let sx = (lparam & 0xFFFF) as i16 as i32;
            let sy = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x: sx, y: sy };
            ScreenToClient(hwnd, &mut pt);
            let w = st.w;
            let h = st.h;
            if IsZoomed(hwnd) == 0 && w > 0 && h > 0 {
                let b = px(7, st.dpi);
                let left = pt.x < b;
                let right = pt.x >= w - b;
                let top = pt.y < b;
                let bottom = pt.y >= h - b;
                if top && left {
                    return HTTOPLEFT as LRESULT;
                }
                if top && right {
                    return HTTOPRIGHT as LRESULT;
                }
                if bottom && left {
                    return HTBOTTOMLEFT as LRESULT;
                }
                if bottom && right {
                    return HTBOTTOMRIGHT as LRESULT;
                }
                if left {
                    return HTLEFT as LRESULT;
                }
                if right {
                    return HTRIGHT as LRESULT;
                }
                if top {
                    return HTTOP as LRESULT;
                }
                if bottom {
                    return HTBOTTOM as LRESULT;
                }
            }
            let title_h = px(40, st.dpi);
            if pt.y < title_h {
                if st
                    .hits
                    .iter()
                    .any(|hit| (hit.id == HIT_MIN || hit.id == HIT_MAX || hit.id == HIT_CLOSE) && hit.contains(pt.x, pt.y))
                {
                    return HTCLIENT as LRESULT;
                }
                return HTCAPTION as LRESULT;
            }
            HTCLIENT as LRESULT
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rect: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rect);
            let w = rect.right.max(1);
            let h = rect.bottom.max(1);
            let mem = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, w, h);
            let old = SelectObject(mem, bmp);
            SetBkMode(mem, TRANSPARENT as i32);
            let st_ptr = state_of(hwnd);
            if !st_ptr.is_null() {
                paint_window(&mut *st_ptr, mem, w, h);
            }
            BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            DeleteObject(bmp as _);
            DeleteDC(mem);
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            let st = &mut *state_of(hwnd);
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let id = hit_at(st, x, y);
            if st.hover != id {
                st.hover = id;
                invalidate(hwnd);
            }
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
            0
        }
        WM_MOUSELEAVE => {
            let st = &mut *state_of(hwnd);
            if st.hover != 0 {
                st.hover = 0;
                invalidate(hwnd);
            }
            st.drag_over = false;
            0
        }
        WM_LBUTTONDOWN => {
            let st = &mut *state_of(hwnd);
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            st.press = hit_at(st, x, y);
            0
        }
        WM_LBUTTONUP => {
            let id = {
                let st = &mut *state_of(hwnd);
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let up = hit_at(st, x, y);
                let pressed = st.press;
                st.press = 0;
                if pressed != 0 && pressed == up {
                    pressed
                } else {
                    0
                }
            };
            if id != 0 {
                run_action(hwnd, id);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let st = &mut *state_of(hwnd);
            if st.page == PAGE_HISTORY {
                let delta = ((wparam >> 16) & 0xFFFF) as i16 as i32;
                let step = if delta > 0 { -3 } else if delta < 0 { 3 } else { 0 };
                let old = st.hist_scroll;
                st.hist_scroll = (st.hist_scroll + step).max(0);
                if st.hist_scroll != old {
                    st.sig = signature(st);
                    invalidate(hwnd);
                }
            }
            0
        }
        WM_DROPFILES => {
            let hdrop = wparam as windows_sys::Win32::UI::Shell::HDROP;
            let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
            let mut paths = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len as usize + 1];
                let got = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len + 1);
                if got > 0 {
                    paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..got as usize])));
                }
            }
            DragFinish(hdrop);
            let st = &mut *state_of(hwnd);
            st.drag_over = false;
            add_files(st, paths);
            invalidate(hwnd);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_ID {
                let st = &mut *state_of(hwnd);
                if refresh_dynamic(st) {
                    invalidate(hwnd);
                }
            }
            0
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            theme::refresh_system();
            apply_window_theme(hwnd);
            invalidate(hwnd);
            0
        }
        WM_QUERYENDSESSION => 1,
        WM_CLOSE => {
            hide_main();
            0
        }
        WM_DESTROY => {
            let st = state_of(hwnd);
            if !st.is_null() {
                let mut boxed = Box::from_raw(st);
                stop_timer(&mut boxed);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            MAIN_HWND.store(0, Ordering::SeqCst);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------- public API

pub fn create(instance: windows_sys::Win32::Foundation::HINSTANCE) -> bool {
    unsafe {
        let class = wide(CLASS_NAME);
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW as *const u16) as _,
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc);

        let dpi = popup_dpi();
        let w = px(960, dpi);
        let h = px(660, dpi);
        let mut work: RECT = std::mem::zeroed();
        let ok = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut _, 0);
        let (wx, wy) = if ok != 0 {
            (work.left, work.top)
        } else {
            (0, 0)
        };
        let x = wx + ((work.right - work.left - w) / 2).max(0);
        let y = wy + ((work.bottom - work.top - h) / 2).max(0);

        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide(TITLE).as_ptr(),
            windows_sys::Win32::UI::WindowsAndMessaging::WS_POPUP
                | windows_sys::Win32::UI::WindowsAndMessaging::WS_THICKFRAME
                | windows_sys::Win32::UI::WindowsAndMessaging::WS_MINIMIZEBOX
                | windows_sys::Win32::UI::WindowsAndMessaging::WS_MAXIMIZEBOX,
            x,
            y,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return false;
        }
        MAIN_HWND.store(hwnd as isize, Ordering::SeqCst);
        apply_window_theme(hwnd);

        let initial: Vec<PathBuf> = INITIAL_FILES
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        let show = SHOW_ON_START.swap(false, Ordering::SeqCst);
        if !initial.is_empty() {
            if let Some(st) = state_of(hwnd).as_mut() {
                add_files_external(st, initial);
            }
            show_main();
        } else if show {
            show_main();
        }
        true
    }
}

fn popup_dpi() -> i32 {
    unsafe {
        let d = windows_sys::Win32::UI::HiDpi::GetDpiForSystem();
        if d == 0 {
            96
        } else {
            d as i32
        }
    }
}

pub fn queue_initial_files(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    if let Ok(mut slot) = INITIAL_FILES.lock() {
        slot.extend(paths);
    }
}

pub fn queue_show_on_start() {
    SHOW_ON_START.store(true, Ordering::SeqCst);
}

pub fn show_main() {
    let raw = MAIN_HWND.load(Ordering::SeqCst) as HWND;
    if raw.is_null() {
        return;
    }
    unsafe {
        let had_focus = IsIconic(raw) != 0;
        let _ = had_focus;
        ShowWindow(raw, SW_SHOW);
        if IsIconic(raw) != 0 {
            ShowWindow(raw, SW_RESTORE);
        }
        if let Some(st) = state_of(raw).as_mut() {
            refresh_history_if_changed(st);
            ensure_timer(st);
            st.sig = signature(st);
        }
        SetForegroundWindow(raw);
        BringWindowToTop(raw);
        invalidate(raw);
        UpdateWindow(raw);
    }
    crate::discovery::request_scan();
}

pub fn hide_main() {
    let raw = MAIN_HWND.load(Ordering::SeqCst) as HWND;
    if raw.is_null() {
        return;
    }
    unsafe {
        if let Some(st) = state_of(raw).as_mut() {
            stop_timer(st);
        }
        ShowWindow(raw, windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE);
    }
}

pub fn is_visible() -> bool {
    let raw = MAIN_HWND.load(Ordering::SeqCst) as HWND;
    if raw.is_null() {
        return false;
    }
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(raw) != 0 }
}

pub fn receive_files(paths: Vec<PathBuf>) {
    let raw = MAIN_HWND.load(Ordering::SeqCst) as HWND;
    if raw.is_null() {
        queue_initial_files(paths);
        return;
    }
    let was_visible = is_visible();
    unsafe {
        if let Some(st) = state_of(raw).as_mut() {
            add_files_external(st, paths);
            st.sig = signature(st);
        }
    }
    show_main();
    if was_visible {
        invalidate(raw);
    }
}

#[allow(dead_code)]
fn _unused(_: DrawnHit) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_external_send_hides_after_dispatch() {
        assert!(should_close_after_send(true, 1));
        assert!(!should_close_after_send(false, 1));
        assert!(!should_close_after_send(true, 0));
        assert!(!should_close_after_send(false, 0));
    }
}
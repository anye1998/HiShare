use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: u32,
    pub surface: u32,
    pub surface_alt: u32,
    pub sidebar: u32,
    pub main: u32,
    pub sub: u32,
    pub hint: u32,
    pub line: u32,
    pub border: u32,
    pub hover: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_soft: u32,
    pub on_accent: u32,
    pub icon_ink: u32,
    pub error: u32,
    pub success: u32,
    pub warning: u32,
    pub media: u32,
    pub file_body: u32,
    pub file_line: u32,
    pub ask: u32,
    pub icon_bg: u32,
    pub btn_bg: u32,
    pub btn_text: u32,
    pub btn_hover_bg: u32,
    pub input_bg: u32,
    pub toast_bg: u32,
    pub toast_bg_hover: u32,
    pub toast_border: u32,
    pub toast_title: u32,
    pub toast_body: u32,
    pub shadow: u32,
}

const LIGHT: Palette = Palette {
    bg: 0x00FF_FFFF,
    surface: 0x00FF_FFFF,
    surface_alt: 0x00F8_F6F5,
    sidebar: 0x00F9_F7F7,
    main: 0x001A_1A1A,
    sub: 0x0093_8E8E,
    hint: 0x00B4_B0B8,
    line: 0x00EA_E5E5,
    border: 0x00E6_E2E9,
    hover: 0x00F7_F2F2,
    accent: 0x00C0_6700,
    accent_hover: 0x00D2_7A12,
    accent_soft: 0x00FE_F0E8,
    on_accent: 0x00FF_FFFF,
    icon_ink: 0x00FF_FFFF,
    error: 0x0030_3BFF,
    success: 0x0046_961E,
    warning: 0x0022_8BE6,
    media: 0x0035_C734,
    file_body: 0x00F6_F5F7,
    file_line: 0x00D6_D4DA,
    ask: 0x0078_747D,
    icon_bg: 0x00FF_F2EA,
    btn_bg: 0x00E1_DDF9,
    btn_text: 0x007A_70C2,
    btn_hover_bg: 0x00EA_E7FC,
    input_bg: 0x00FF_FFFF,
    toast_bg: 0x00FF_FFFF,
    toast_bg_hover: 0x00FD_FA_FB,
    toast_border: 0x00EC_E2E7,
    toast_title: 0x001A_10_14,
    toast_body: 0x004B_40_45,
    shadow: 0x0000_0000,
};

const DARK: Palette = Palette {
    bg: 0x001B_1818,
    surface: 0x0024_2020,
    surface_alt: 0x002A_2626,
    sidebar: 0x0017_1414,
    main: 0x00F5_F3F3,
    sub: 0x00B0_A6A6,
    hint: 0x0080_7676,
    line: 0x003A_3434,
    border: 0x0046_3E3E,
    hover: 0x0034_2D2D,
    accent: 0x00FF_8D4C,
    accent_hover: 0x00FF_A066,
    accent_soft: 0x0052_3423,
    on_accent: 0x00FF_FFFF,
    icon_ink: 0x00FF_FFFF,
    error: 0x0054_60FF,
    success: 0x0080_DE4A,
    warning: 0x004C_A6FF,
    media: 0x007C_DA4A,
    file_body: 0x002E_2A2A,
    file_line: 0x004A_4242,
    ask: 0x00A8_9E9E,
    icon_bg: 0x0052_3423,
    btn_bg: 0x003E_3028,
    btn_text: 0x00A8_C0FF,
    btn_hover_bg: 0x004A_3A30,
    input_bg: 0x002C_2626,
    toast_bg: 0x0024_2020,
    toast_bg_hover: 0x002E_2A2A,
    toast_border: 0x0046_3E3E,
    toast_title: 0x00F5_F3F3,
    toast_body: 0x00C8_BEBE,
    shadow: 0x0010_0C0C,
};

pub const RADIUS: i32 = 22;

pub const FACE: &str = "Microsoft YaHei UI";

pub fn px(v: i32, dpi: i32) -> i32 {
    v * dpi.max(96) / 96
}

const MODE_UNKNOWN: u8 = 255;
const MODE_SYSTEM: u8 = 0;
const MODE_LIGHT: u8 = 1;
const MODE_DARK: u8 = 2;

static MODE: AtomicU8 = AtomicU8::new(MODE_UNKNOWN);
static SYSTEM_DARK: AtomicU8 = AtomicU8::new(0);

pub fn mode_name(mode: u8) -> &'static str {
    match mode {
        MODE_LIGHT => "light",
        MODE_DARK => "dark",
        _ => "system",
    }
}

pub fn parse_mode(text: &str) -> u8 {
    match text.trim().to_ascii_lowercase().as_str() {
        "light" => MODE_LIGHT,
        "dark" => MODE_DARK,
        _ => MODE_SYSTEM,
    }
}

#[cfg(windows)]
fn read_system_dark() -> bool {
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };

    let sub = crate::ui::text::wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let value = crate::ui::text::wide("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut _,
            &mut size,
        )
    };
    rc == 0 && data == 0
}

#[cfg(not(windows))]
fn read_system_dark() -> bool {
    false
}

pub fn refresh_system() {
    SYSTEM_DARK.store(u8::from(read_system_dark()), Ordering::SeqCst);
}

pub fn init() {
    let mode = crate::config::string("theme")
        .map(|s| parse_mode(&s))
        .unwrap_or(MODE_SYSTEM);
    MODE.store(mode, Ordering::SeqCst);
    refresh_system();
}

fn ensure_mode() -> u8 {
    let mode = MODE.load(Ordering::SeqCst);
    if mode == MODE_UNKNOWN {
        init();
        return MODE.load(Ordering::SeqCst);
    }
    mode
}

pub fn mode() -> u8 {
    ensure_mode()
}

pub fn is_dark() -> bool {
    match ensure_mode() {
        MODE_DARK => true,
        MODE_LIGHT => false,
        _ => SYSTEM_DARK.load(Ordering::SeqCst) != 0,
    }
}

pub fn palette() -> Palette {
    if is_dark() {
        DARK
    } else {
        LIGHT
    }
}

pub fn palette_for(dark: bool) -> Palette {
    if dark {
        DARK
    } else {
        LIGHT
    }
}

pub fn set_mode(mode: u8) -> Result<(), String> {
    let mode = match mode {
        MODE_LIGHT => MODE_LIGHT,
        MODE_DARK => MODE_DARK,
        _ => MODE_SYSTEM,
    };
    crate::config::set_string("theme", mode_name(mode)).map_err(|e| e.to_string())?;
    MODE.store(mode, Ordering::SeqCst);
    refresh_system();
    notify_own_windows();
    Ok(())
}

#[cfg(windows)]
pub fn notify_own_windows() {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, BOOL};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, PostMessageW, WM_THEMECHANGED,
    };

    unsafe extern "system" fn visit(hwnd: HWND, _lp: LPARAM) -> BOOL {
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n > 0 {
            let name = String::from_utf16_lossy(&buf[..n as usize]);
            if name.starts_with("HiShare") {
                PostMessageW(hwnd, WM_THEMECHANGED, 0, 0);
            }
        }
        1
    }
    unsafe {
        EnumWindows(Some(visit), 0);
    }
}

#[cfg(not(windows))]
pub fn notify_own_windows() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn px_scales_with_dpi() {
        assert_eq!(px(20, 96), 20);
        assert_eq!(px(20, 120), 25);
        assert_eq!(px(20, 0), 20, "dpi 取不到时按 96 处理，不能除出 0");
    }

    #[test]
    fn palette_is_consistent() {
        let light = palette_for(false);
        let dark = palette_for(true);
        assert_ne!(light.bg, dark.bg);
        assert_ne!(light.main, dark.main);
        assert_eq!(RADIUS, 22);
        assert_eq!(light.accent, 0x00C0_6700);
    }

    #[test]
    fn modes_round_trip() {
        assert_eq!(parse_mode("light"), MODE_LIGHT);
        assert_eq!(parse_mode("dark"), MODE_DARK);
        assert_eq!(parse_mode("nonsense"), MODE_SYSTEM);
        assert_eq!(mode_name(MODE_DARK), "dark");
    }
}
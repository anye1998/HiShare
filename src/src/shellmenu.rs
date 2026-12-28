#![cfg(windows)]

use crate::ui::text::wide;

const VERB_FILE: &str = "Software\\Classes\\*\\shell\\HiShareSend";
const VERB_DIR: &str = "Software\\Classes\\Directory\\shell\\HiShareSend";
const SENDTO: &str = "Microsoft\\Windows\\SendTo";
const LNK_NAME: &str = "HiShare 发送.lnk";

fn exe_path() -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("hishare.exe"))
}

pub fn desired_command() -> String {
    format!("\"{}\" --send \"%1\"", exe_path().display())
}

fn lnk_path() -> std::path::PathBuf {
    let appdata = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    appdata.join(SENDTO).join(LNK_NAME)
}

unsafe fn set_value(key: windows_sys::Win32::System::Registry::HKEY, name: Option<&str>, data: &str) -> u32 {
    use windows_sys::Win32::System::Registry::{RegSetValueExW, REG_SZ};
    let name_w = name.map(wide);
    let bytes = wide(data);
    RegSetValueExW(
        key,
        name_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null()),
        0,
        REG_SZ,
        bytes.as_ptr() as *const u8,
        (bytes.len() * 2) as u32,
    )
}

unsafe fn write_verb(root: &str, exe: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_SZ,
    };

    let mut key: HKEY = std::ptr::null_mut();
    let sub = wide(root);
    let rc = RegCreateKeyExW(
        HKEY_CURRENT_USER,
        sub.as_ptr(),
        0,
        std::ptr::null(),
        0,
        KEY_WRITE,
        std::ptr::null(),
        &mut key,
        std::ptr::null_mut(),
    );
    if rc != 0 {
        return Err(format!("无法创建右键菜单注册表项（错误码 {rc}）"));
    }
    let mut fail = set_value(key, None, "用 HiShare 发送");
    if fail == 0 {
        let icon = format!("{exe},0");
        fail = set_value(key, Some("Icon"), &icon);
    }
    if fail == 0 {
        fail = set_value(key, Some("MultiSelectModel"), "Player");
    }
    let mut cmd_key: HKEY = std::ptr::null_mut();
    if fail == 0 {
        let cmd_sub = wide(&format!("{root}\\command"));
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            cmd_sub.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_WRITE,
            std::ptr::null(),
            &mut cmd_key,
            std::ptr::null_mut(),
        );
        if rc != 0 {
            fail = rc;
        } else {
            let command = desired_command();
            let bytes = wide(&command);
            fail = RegSetValueExW(
                cmd_key,
                std::ptr::null(),
                0,
                REG_SZ,
                bytes.as_ptr() as *const u8,
                (bytes.len() * 2) as u32,
            );
            RegCloseKey(cmd_key);
        }
    }
    RegCloseKey(key);
    if fail != 0 {
        Err(format!("写入右键菜单注册表失败（错误码 {fail}）"))
    } else {
        Ok(())
    }
}

fn current_command() -> Option<String> {
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ,
    };
    let sub = wide(&format!("{VERB_FILE}\\command"));
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

pub fn is_installed() -> bool {
    crate::config::bool_value("context_menu", true)
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    if on {
        let exe = exe_path().display().to_string();
        unsafe {
            write_verb(VERB_FILE, &exe)?;
        }
        let dir_result = unsafe { write_verb(VERB_DIR, &exe) };
        let _ = std::fs::remove_file(lnk_path());
        crate::config::set_bool("context_menu", true).map_err(|e| e.to_string())?;
        if let Err(e) = dir_result {
            crate::tray::log_line(&format!("[右键菜单] 文件夹菜单注册失败：{e}"));
        }
        crate::tray::log_line("[右键菜单] 已启用资源管理器右键发送");
        Ok(())
    } else {
        use windows_sys::Win32::System::Registry::{
            RegDeleteTreeW, HKEY_CURRENT_USER,
        };
        let a = wide(VERB_FILE);
        let b = wide(VERB_DIR);
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, a.as_ptr());
            RegDeleteTreeW(HKEY_CURRENT_USER, b.as_ptr());
        }
        let _ = std::fs::remove_file(lnk_path());
        crate::config::set_bool("context_menu", false).map_err(|e| e.to_string())?;
        crate::tray::log_line("[右键菜单] 已关闭并清理资源管理器右键发送");
        Ok(())
    }
}

pub fn ensure() {
    if !is_installed() {
        return;
    }
    let need_registry = current_command().as_deref() != Some(desired_command().as_str());
    if need_registry {
        if let Err(e) = set_enabled(true) {
            crate::tray::log_line(&format!("[右键菜单] 自动注册失败：{e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_quotes_exe_and_placeholder() {
        let command = desired_command();
        assert!(command.contains("--send"));
        assert!(command.contains("\"%1\""));
        assert!(command.starts_with('"'));
    }

    #[test]
    fn legacy_lnk_name_is_stable_for_cleanup() {
        assert_eq!(LNK_NAME, "HiShare 发送.lnk");
        assert!(lnk_path().parent().map(|p| p.ends_with("SendTo")).unwrap_or(false));
        assert_eq!(lnk_path().file_name().and_then(|s| s.to_str()), Some(LNK_NAME));
    }
}
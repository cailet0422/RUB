//! Small HKEY_CURRENT_USER registry helpers.

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetValueExW,
};
use windows::core::HSTRING;

fn write(path: &str, name: Option<&str>, kind: REG_VALUE_TYPE, data: &[u8]) -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        let r = RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, None, REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None);
        if r.is_err() {
            return Err(format!("registry {path}: {}", r.0));
        }
        let n = match name {
            Some(n) => HSTRING::from(n),
            None => HSTRING::new(),
        };
        let r2 = RegSetValueExW(key, &n, None, kind, Some(data));
        let _ = RegCloseKey(key);
        if r2.is_err() {
            return Err(format!("registry value {path}: {}", r2.0));
        }
    }
    Ok(())
}

/// Set a string value (`None` = the key's default value).
pub fn set_str(path: &str, name: Option<&str>, value: &str) -> Result<(), String> {
    let data: Vec<u8> = value.encode_utf16().chain(Some(0)).flat_map(|c| c.to_le_bytes()).collect();
    write(path, name, REG_SZ, &data)
}

pub fn set_dword(path: &str, name: &str, value: u32) -> Result<(), String> {
    write(path, Some(name), REG_DWORD, &value.to_le_bytes())
}

pub fn get_str(path: &str, name: &str) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    unsafe {
        let r = RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size));
        if r.is_err() {
            return None;
        }
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Delete a key and everything below it.
pub fn delete_tree(path: &str) {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path));
        let _ = windows::Win32::System::Registry::RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(path));
    }
}

pub fn delete_value(path: &str, name: &str) {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name));
    }
}

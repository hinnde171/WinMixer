use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWCP_ROUND,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Controls::MARGINS;

const PERSONALIZE_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const ACCENT_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent");
const DWM_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\DWM");

#[derive(Clone, Debug)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub is_taskbar_dark: bool,
    pub transparency_enabled: bool,

    pub flyout_bg: D2D1_COLOR_F,
    pub card_bg: D2D1_COLOR_F,
    pub card_expanded: D2D1_COLOR_F,
    pub card_border: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,
    pub footer_bg: D2D1_COLOR_F,

    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_tertiary: D2D1_COLOR_F,

    pub control_fill: D2D1_COLOR_F,
    pub control_hover: D2D1_COLOR_F,
    pub control_border: D2D1_COLOR_F,

    pub subtle_hover: D2D1_COLOR_F,
    pub subtle_pressed: D2D1_COLOR_F,

    pub slider_track: D2D1_COLOR_F,
    pub thumb_outer: D2D1_COLOR_F,
    pub thumb_border: D2D1_COLOR_F,
    pub thumb_shadow: D2D1_COLOR_F,
    pub scroll_thumb: D2D1_COLOR_F,

    pub accent: D2D1_COLOR_F,
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: a as f32 / 255.0,
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    rgba(r, g, b, 255)
}

impl ThemePalette {
    pub fn load() -> Self {
        let is_dark = read_reg_u32(PERSONALIZE_KEY, w!("AppsUseLightTheme")).unwrap_or(0) == 0;
        let is_taskbar_dark =
            read_reg_u32(PERSONALIZE_KEY, w!("SystemUsesLightTheme")).unwrap_or(0) == 0;
        let transparency_enabled =
            read_reg_u32(PERSONALIZE_KEY, w!("EnableTransparency")).unwrap_or(0) != 0;
        let accent = read_system_accent(is_dark);

        if is_dark {
            Self {
                is_dark,
                is_taskbar_dark,
                transparency_enabled,
                flyout_bg: if transparency_enabled {
                    rgba(0x20, 0x20, 0x20, 0xC4)
                } else {
                    rgb(0x20, 0x20, 0x20)
                },
                card_bg: if transparency_enabled {
                    rgba(0xFF, 0xFF, 0xFF, 0x13)
                } else {
                    rgb(0x2B, 0x2B, 0x2B)
                },
                card_expanded: if transparency_enabled {
                    rgba(0xFF, 0xFF, 0xFF, 0x0B)
                } else {
                    rgb(0x26, 0x26, 0x26)
                },
                card_border: rgba(0x00, 0x00, 0x00, 0x22),
                divider: rgba(0xFF, 0xFF, 0xFF, 0x16),
                footer_bg: if transparency_enabled {
                    rgba(0x16, 0x16, 0x16, 0x45)
                } else {
                    rgb(0x1C, 0x1C, 0x1C)
                },
                text_primary: rgb(0xFF, 0xFF, 0xFF),
                text_secondary: rgba(0xFF, 0xFF, 0xFF, 0xC5),
                text_tertiary: rgba(0xFF, 0xFF, 0xFF, 0x88),
                control_fill: rgba(0xFF, 0xFF, 0xFF, 0x0F),
                control_hover: rgba(0xFF, 0xFF, 0xFF, 0x1A),
                control_border: rgba(0xFF, 0xFF, 0xFF, 0x14),
                subtle_hover: rgba(0xFF, 0xFF, 0xFF, 0x12),
                subtle_pressed: rgba(0xFF, 0xFF, 0xFF, 0x0B),
                slider_track: rgba(0xFF, 0xFF, 0xFF, 0x88),
                thumb_outer: rgb(0x45, 0x45, 0x45),
                thumb_border: rgba(0xFF, 0xFF, 0xFF, 0x28),
                thumb_shadow: rgba(0x00, 0x00, 0x00, 0x55),
                scroll_thumb: rgba(0xFF, 0xFF, 0xFF, 0x55),
                accent,
            }
        } else {
            Self {
                is_dark,
                is_taskbar_dark,
                transparency_enabled,
                flyout_bg: if transparency_enabled {
                    rgba(0xF3, 0xF3, 0xF3, 0xD8)
                } else {
                    rgb(0xF3, 0xF3, 0xF3)
                },
                card_bg: if transparency_enabled {
                    rgba(0xFF, 0xFF, 0xFF, 0xB3)
                } else {
                    rgb(0xFB, 0xFB, 0xFB)
                },
                card_expanded: rgb(0xF6, 0xF6, 0xF6),
                card_border: rgba(0x00, 0x00, 0x00, 0x14),
                divider: rgba(0x00, 0x00, 0x00, 0x12),
                footer_bg: if transparency_enabled {
                    rgba(0xE8, 0xE8, 0xE8, 0x55)
                } else {
                    rgb(0xEC, 0xEC, 0xEC)
                },
                text_primary: rgba(0x00, 0x00, 0x00, 0xE4),
                text_secondary: rgba(0x00, 0x00, 0x00, 0x9E),
                text_tertiary: rgba(0x00, 0x00, 0x00, 0x72),
                control_fill: rgba(0xFF, 0xFF, 0xFF, 0xB3),
                control_hover: rgba(0xFF, 0xFF, 0xFF, 0xEB),
                control_border: rgba(0x00, 0x00, 0x00, 0x1A),
                subtle_hover: rgba(0x00, 0x00, 0x00, 0x0D),
                subtle_pressed: rgba(0x00, 0x00, 0x00, 0x07),
                slider_track: rgba(0x00, 0x00, 0x00, 0x72),
                thumb_outer: rgb(0xFF, 0xFF, 0xFF),
                thumb_border: rgba(0x00, 0x00, 0x00, 0x28),
                thumb_shadow: rgba(0x00, 0x00, 0x00, 0x28),
                scroll_thumb: rgba(0x00, 0x00, 0x00, 0x55),
                accent,
            }
        }
    }
}

pub fn apply_window_chrome(hwnd: HWND, theme: &ThemePalette) {
    unsafe {
        let dark: i32 = if theme.is_dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        let corner = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        let border_color: u32 = if theme.is_dark { 0x003D3D3D } else { 0x00CFCFCF };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_color as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );

        let backdrop = if theme.transparency_enabled {
            DWMSBT_TRANSIENTWINDOW.0
        } else {
            DWMSBT_NONE.0
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        let margins = if theme.transparency_enabled {
            MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            }
        } else {
            MARGINS {
                cxLeftWidth: 0,
                cxRightWidth: 0,
                cyTopHeight: 0,
                cyBottomHeight: 0,
            }
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

pub fn enable_dark_context_menus(is_dark: bool) {
    unsafe {
        if let Ok(module) = LoadLibraryW(w!("uxtheme.dll")) {
            type SetPreferredAppModeFn = extern "system" fn(i32) -> i32;
            type FlushMenuThemesFn = extern "system" fn();

            // Ordinal 135: SetPreferredAppMode (1 = AllowDark, 3 = ForceLight)
            if let Some(proc_fn) = GetProcAddress(module, windows::core::PCSTR(135usize as *const u8)) {
                let set_mode: SetPreferredAppModeFn = std::mem::transmute(proc_fn);
                let mode = if is_dark { 1 } else { 3 };
                let _ = set_mode(mode);
            }
            // Ordinal 136: FlushMenuThemes
            if let Some(flush_fn) = GetProcAddress(module, windows::core::PCSTR(136usize as *const u8)) {
                let flush: FlushMenuThemesFn = std::mem::transmute(flush_fn);
                flush();
            }
            let _ = s!("");
        }
    }
}

fn read_system_accent(is_dark: bool) -> D2D1_COLOR_F {
    if let Some(palette) = read_reg_bytes(ACCENT_KEY, w!("AccentPalette")) {
        if palette.len() >= 28 {
            let offset = if is_dark { 4 } else { 16 };
            return rgb(palette[offset], palette[offset + 1], palette[offset + 2]);
        }
    }
    if let Some(abgr) = read_reg_u32(DWM_KEY, w!("AccentColor")) {
        let r = (abgr & 0xFF) as u8;
        let g = ((abgr >> 8) & 0xFF) as u8;
        let b = ((abgr >> 16) & 0xFF) as u8;
        return rgb(r, g, b);
    }
    if is_dark {
        rgb(0x60, 0xCD, 0xFF)
    } else {
        rgb(0x00, 0x5F, 0xB8)
    }
}

fn read_reg_u32(subkey: PCWSTR, value: PCWSTR) -> Option<u32> {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut val_type = REG_VALUE_TYPE::default();
        let status = RegQueryValueExW(
            hkey,
            value,
            None,
            Some(&mut val_type),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if status.is_ok() { Some(val) } else { None }
    }
}

fn read_reg_bytes(subkey: PCWSTR, value: PCWSTR) -> Option<Vec<u8>> {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut size: u32 = 0;
        let mut val_type = REG_VALUE_TYPE::default();
        if RegQueryValueExW(hkey, value, None, Some(&mut val_type), None, Some(&mut size)).is_err()
            || size == 0
        {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let status = RegQueryValueExW(
            hkey,
            value,
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if status.is_ok() {
            buf.truncate(size as usize);
            Some(buf)
        } else {
            None
        }
    }
}

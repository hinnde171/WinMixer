use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
    NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, RegisterWindowMessageW,
    SetForegroundWindow, TrackPopupMenuEx, HICON, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, SM_CXSMICON, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_APP,
};

use crate::autostart;
use crate::icons::render_tray_speaker_icon;

pub const WM_TRAYICON: u32 = WM_APP + 10;
pub const IDM_OPEN: u32 = 1001;
pub const IDM_MORE_SETTINGS: u32 = 1002;
pub const IDM_AUTOSTART: u32 = 1003;
pub const IDM_EXIT: u32 = 1004;

pub struct TrayIcon {
    hwnd: HWND,
    current_icon: HICON,
    tooltip: String,
    last_glyph_key: i32,
    visible: bool,
    pub taskbar_created_msg: u32,
}

impl TrayIcon {
    pub fn new(hwnd: HWND) -> Self {
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        Self {
            hwnd,
            current_icon: HICON::default(),
            tooltip: "WinMixer".to_string(),
            last_glyph_key: -1,
            visible: false,
            taskbar_created_msg,
        }
    }

    pub fn show(&mut self, device_name: &str, volume: f32, muted: bool, taskbar_dark: bool) {
        self.update_state(device_name, volume, muted, taskbar_dark);
        if !self.visible {
            let mut nid = self.build_nid(NIF_MESSAGE | NIF_ICON | NIF_TIP);
            unsafe {
                if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                    self.visible = true;
                    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                    let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
                }
            }
        }
    }

    pub fn re_add(&mut self, device_name: &str, volume: f32, muted: bool, taskbar_dark: bool) {
        self.visible = false;
        self.last_glyph_key = -1;
        self.show(device_name, volume, muted, taskbar_dark);
    }

    pub fn update_state(&mut self, device_name: &str, volume: f32, muted: bool, taskbar_dark: bool) {
        let vol = volume.clamp(0.0, 1.0);
        let pct = (vol * 100.0).round() as i32;
        let prefix = if muted { "Muted - " } else { "" };
        let mut tip = format!("{prefix}{device_name}: {pct}%");
        if tip.chars().count() > 127 {
            tip = tip.chars().take(127).collect();
        }
        self.tooltip = tip;

        let bucket = if muted || vol <= 0.005 {
            0
        } else if vol < 0.34 {
            1
        } else if vol < 0.67 {
            2
        } else {
            3
        };
        let glyph_key = bucket | if taskbar_dark { 0x100 } else { 0 };
        if glyph_key != self.last_glyph_key || self.current_icon.is_invalid() {
            self.last_glyph_key = glyph_key;
            let dpi = unsafe { GetDpiForWindow(self.hwnd).max(96) };
            let icon_size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16) as u32 };
            if let Some(new_icon) =
                render_tray_speaker_icon(vol, muted, taskbar_dark, icon_size.max(24))
            {
                let old = self.current_icon;
                self.current_icon = new_icon;
                if !old.is_invalid() {
                    unsafe {
                        let _ = DestroyIcon(old);
                    }
                }
            }
        }

        if self.visible {
            let nid = self.build_nid(NIF_ICON | NIF_TIP);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
    }

    pub fn get_icon_rect(&self) -> Option<RECT> {
        if !self.visible {
            return None;
        }
        let id = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            guidItem: windows::core::GUID::zeroed(),
        };
        unsafe { Shell_NotifyIconGetRect(&id).ok() }
    }

    fn build_nid(&self, flags: windows::Win32::UI::Shell::NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
        let mut tip_buf = [0u16; 128];
        for (i, ch) in self.tooltip.encode_utf16().take(127).enumerate() {
            tip_buf[i] = ch;
        }
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: flags,
            uCallbackMessage: WM_TRAYICON,
            hIcon: self.current_icon,
            szTip: tip_buf,
            ..Default::default()
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        if self.visible {
            let nid = self.build_nid(windows::Win32::UI::Shell::NOTIFY_ICON_DATA_FLAGS(0));
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.visible = false;
        }
        if !self.current_icon.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.current_icon);
            }
            self.current_icon = HICON::default();
        }
    }
}

pub fn show_native_context_menu(hwnd: HWND, include_open: bool) -> u32 {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        if include_open {
            let _ = AppendMenuW(menu, MF_STRING, IDM_OPEN as usize, w!("Open WinMixer"));
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                IDM_MORE_SETTINGS as usize,
                w!("More volume settings"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        }
        let auto_flags = if autostart::is_enabled() {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            menu,
            auto_flags,
            IDM_AUTOSTART as usize,
            w!("Start with Windows"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, IDM_EXIT as usize, w!("Exit WinMixer"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(
            menu,
            (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        cmd.0 as u32
    }
}

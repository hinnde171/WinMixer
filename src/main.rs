#![cfg_attr(not(test), windows_subsystem = "windows")]

mod audio;
mod autostart;
mod icons;
mod theme;
mod tray;
mod ui;

use std::cell::RefCell;
use std::time::Instant;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{ShellExecuteW, NIN_SELECT};
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const HTCLIENT: u32 = 1;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetCursor, TranslateMessage,
    HWND_BROADCAST, IDC_ARROW, IDC_HAND, MSG, SW_SHOWNORMAL, WA_INACTIVE, WM_ACTIVATE,
    WM_CONTEXTMENU, WM_DESTROY, WM_DWMCOLORIZATIONCOLORCHANGED, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR,
    WM_SETTINGCHANGE, WNDCLASSW, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use audio::{AudioEngine, WM_APP_AUDIO_UPDATED};
use theme::{enable_dark_context_menus, ThemePalette};
use tray::{
    show_native_context_menu, TrayIcon, IDM_AUTOSTART, IDM_EXIT, IDM_MORE_SETTINGS, IDM_OPEN,
    WM_TRAYICON,
};
use ui::flyout::FlyoutRenderer;
use ui::layout::{HitTarget, SliderTarget};

struct AppState {
    hwnd: HWND,
    audio: AudioEngine,
    tray: TrayIcon,
    flyout: FlyoutRenderer,
    show_flyout_msg: u32,
    tracking_leave: bool,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let show_msg = RegisterWindowMessageW(w!("WinMixer_ShowFlyout_v1"));

        // Single-instance guard
        let mutex = CreateMutexW(None, true, w!(r"Local\WinMixer_SingleInstance_v1"));
        if let Ok(h) = mutex {
            if windows::Win32::Foundation::GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = PostMessageW(HWND_BROADCAST, show_msg, WPARAM(0), LPARAM(0));
                let _ = CloseHandle(h);
                CoUninitialize();
                return;
            }
        }

        let theme = ThemePalette::load();
        enable_dark_context_menus(theme.is_dark);

        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("WinMixerFlyoutClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name,
            w!("WinMixer"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            392,
            300,
            None,
            None,
            hinstance,
            None,
        )
        .expect("CreateWindowExW failed");

        let audio = AudioEngine::new(hwnd.0 as isize);
        let mut tray = TrayIcon::new(hwnd);
        let snap = audio.snapshot();
        tray.show(
            &snap.default_device_name,
            snap.master_volume,
            snap.is_master_muted,
            theme.is_taskbar_dark,
        );

        let flyout = FlyoutRenderer::new(hwnd, theme);

        APP.with(|cell| {
            *cell.borrow_mut() = Some(AppState {
                hwnd,
                audio,
                tray,
                flyout,
                show_flyout_msg: show_msg,
                tracking_leave: false,
            });
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        APP.with(|cell| {
            *cell.borrow_mut() = None;
        });

        if let Ok(h) = mutex {
            let _ = CloseHandle(h);
        }
        CoUninitialize();
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let mut handled = false;
    let mut result = LRESULT(0);

    APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = borrow.as_mut() else {
            return;
        };

        if msg == app.show_flyout_msg && app.show_flyout_msg != 0 {
            app.audio.refresh();
            let snap = app.audio.snapshot();
            let anchor = app.tray.get_icon_rect();
            app.flyout.show(&snap, anchor);
            handled = true;
            return;
        }

        if msg == app.tray.taskbar_created_msg && app.tray.taskbar_created_msg != 0 {
            let snap = app.audio.snapshot();
            app.tray.re_add(
                &snap.default_device_name,
                snap.master_volume,
                snap.is_master_muted,
                app.flyout.theme.is_taskbar_dark,
            );
            handled = true;
            return;
        }

        match msg {
            WM_APP_AUDIO_UPDATED => {
                let snap = app.audio.snapshot();
                app.tray.update_state(
                    &snap.default_device_name,
                    snap.master_volume,
                    snap.is_master_muted,
                    app.flyout.theme.is_taskbar_dark,
                );
                if app.flyout.visible {
                    app.flyout.reposition(&snap, app.tray.get_icon_rect());
                    app.flyout.render(&snap);
                }
                handled = true;
            }
            WM_TRAYICON => {
                let evt = (lparam.0 & 0xFFFF) as u32;
                match evt {
                    NIN_SELECT | NIN_KEYSELECT => {
                        if !app.flyout.visible {
                            app.audio.refresh();
                        }
                        let snap = app.audio.snapshot();
                        let anchor = app.tray.get_icon_rect();
                        app.flyout.toggle(&snap, anchor);
                    }
                    WM_MBUTTONUP => {
                        app.audio.toggle_master_mute();
                    }
                    WM_CONTEXTMENU => {
                        app.flyout.menu_open = true;
                        let cmd = show_native_context_menu(hwnd, true);
                        app.flyout.menu_open = false;
                        handle_menu_command(app, cmd);
                    }
                    _ => {}
                }
                handled = true;
            }
            WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
                let new_theme = ThemePalette::load();
                enable_dark_context_menus(new_theme.is_dark);
                app.flyout.update_theme(new_theme);
                let snap = app.audio.snapshot();
                app.tray.update_state(
                    &snap.default_device_name,
                    snap.master_volume,
                    snap.is_master_muted,
                    app.flyout.theme.is_taskbar_dark,
                );
                if app.flyout.visible {
                    app.flyout.render(&snap);
                }
                handled = true;
            }
            WM_PAINT => {
                let snap = app.audio.snapshot();
                app.flyout.render(&snap);
                let _ = windows::Win32::Graphics::Gdi::ValidateRect(hwnd, None);
                handled = true;
            }
            WM_ACTIVATE => {
                let state = (wparam.0 & 0xFFFF) as u32;
                if state == WA_INACTIVE && !app.flyout.menu_open {
                    app.flyout.last_deactivated = Some(Instant::now());
                    app.flyout.hide();
                }
                handled = true;
            }
            WM_KEYDOWN => {
                if wparam.0 == VK_ESCAPE.0 as usize {
                    app.flyout.hide();
                    handled = true;
                }
            }
            WM_SETCURSOR => {
                let hit_code = (lparam.0 & 0xFFFF) as u32;
                if hit_code == HTCLIENT {
                    let is_interactive = app.flyout.ui.hover_target != HitTarget::None
                        || app.flyout.ui.dragging_slider.is_some();
                    let cursor_id = if is_interactive { IDC_HAND } else { IDC_ARROW };
                    if let Ok(hcur) = LoadCursorW(None, cursor_id) {
                        SetCursor(hcur);
                    }
                    result = LRESULT(1);
                    handled = true;
                }
            }
            WM_MOUSELEAVE => {
                app.tracking_leave = false;
                if app.flyout.visible && app.flyout.ui.hover_target != HitTarget::None {
                    app.flyout.ui.hover_target = HitTarget::None;
                    let snap = app.audio.snapshot();
                    app.flyout.render(&snap);
                }
                handled = true;
            }
            WM_MOUSEMOVE => {
                if !app.flyout.visible {
                    return;
                }
                if !app.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        app.tracking_leave = true;
                    }
                }
                let x_px = (lparam.0 & 0xFFFF) as i16 as i32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let (x, y) = app.flyout.dip_from_px(x_px, y_px);

                if let Some(target) = app.flyout.ui.dragging_slider.clone() {
                    if let Some(layout) = &app.flyout.layout {
                        if let Some(sr) = layout.find_slider_rect(&target) {
                            let val = app.flyout.layout.as_ref().unwrap().slider_value_from_x(sr, x);
                            match target {
                                SliderTarget::Master => app.audio.set_master_volume(val),
                                SliderTarget::App(key) => app.audio.set_group_volume(key, val),
                            }
                            let mut snap = app.audio.snapshot();
                            if let Some(layout_ref) = &app.flyout.layout {
                                let _ = layout_ref;
                            }
                            match &app.flyout.ui.dragging_slider {
                                Some(SliderTarget::Master) => snap.master_volume = val,
                                Some(SliderTarget::App(k)) => {
                                    if let Some(g) = snap.app_groups.iter_mut().find(|g| &g.group_key == k) {
                                        g.volume = val;
                                    }
                                }
                                None => {}
                            }
                            app.flyout.render(&snap);
                        }
                    }
                } else if let Some(layout) = &app.flyout.layout {
                    let hit = layout.hit_test(x, y);
                    if hit != app.flyout.ui.hover_target {
                        app.flyout.ui.hover_target = hit;
                        let snap = app.audio.snapshot();
                        app.flyout.render(&snap);
                    }
                }
                handled = true;
            }
            WM_LBUTTONDOWN => {
                let x_px = (lparam.0 & 0xFFFF) as i16 as i32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let (x, y) = app.flyout.dip_from_px(x_px, y_px);
                let hit = app
                    .flyout
                    .layout
                    .as_ref()
                    .map(|l| l.hit_test(x, y))
                    .unwrap_or(HitTarget::None);

                match hit {
                    HitTarget::SystemDropdown => {
                        app.flyout.ui.system_dropdown_open = !app.flyout.ui.system_dropdown_open;
                        app.flyout.ui.open_app_dropdown = None;
                        let snap = app.audio.snapshot();
                        app.flyout.reposition(&snap, app.tray.get_icon_rect());
                        app.flyout.render(&snap);
                    }
                    HitTarget::SystemDeviceOption(idx) => {
                        if let Some(opt) = app
                            .flyout
                            .layout
                            .as_ref()
                            .and_then(|l| l.system_options.get(idx))
                            .and_then(|o| o.device_id.clone())
                        {
                            app.audio.set_default_device(opt);
                        }
                        app.flyout.ui.system_dropdown_open = false;
                        let snap = app.audio.snapshot();
                        app.flyout.reposition(&snap, app.tray.get_icon_rect());
                        app.flyout.render(&snap);
                    }
                    HitTarget::MasterMute => {
                        app.audio.toggle_master_mute();
                    }
                    HitTarget::MasterSlider => {
                        if let Some(l) = &app.flyout.layout {
                            let val = l.slider_value_from_x(l.master_slider_rect, x);
                            app.audio.set_master_volume(val);
                            app.flyout.begin_slider_drag(SliderTarget::Master);
                            let mut snap = app.audio.snapshot();
                            snap.master_volume = val;
                            app.flyout.render(&snap);
                        }
                    }
                    HitTarget::ResetButton => {
                        app.audio.reset_all_apps();
                        app.flyout.ui.open_app_dropdown = None;
                    }
                    HitTarget::AppMute(key) => {
                        let snap = app.audio.snapshot();
                        if let Some(g) = snap.app_groups.iter().find(|g| g.group_key == key) {
                            app.audio.set_group_mute(key, !g.is_muted);
                        }
                    }
                    HitTarget::AppSlider(key) => {
                        if let Some(l) = &app.flyout.layout {
                            if let Some(sr) = l.find_slider_rect(&SliderTarget::App(key.clone())) {
                                let val = l.slider_value_from_x(sr, x);
                                app.audio.set_group_volume(key.clone(), val);
                                app.flyout.begin_slider_drag(SliderTarget::App(key.clone()));
                                let mut snap = app.audio.snapshot();
                                if let Some(g) = snap.app_groups.iter_mut().find(|g| g.group_key == key) {
                                    g.volume = val;
                                }
                                app.flyout.render(&snap);
                            }
                        }
                    }
                    HitTarget::AppExpand(key) => {
                        app.flyout.ui.system_dropdown_open = false;
                        if app.flyout.ui.expanded_apps.contains(&key) {
                            app.flyout.ui.expanded_apps.remove(&key);
                            if app.flyout.ui.open_app_dropdown.as_deref() == Some(&key) {
                                app.flyout.ui.open_app_dropdown = None;
                            }
                        } else {
                            app.flyout.ui.expanded_apps.insert(key);
                        }
                        let snap = app.audio.snapshot();
                        app.flyout.reposition(&snap, app.tray.get_icon_rect());
                        app.flyout.render(&snap);
                    }
                    HitTarget::AppOutputDropdown(key) => {
                        app.flyout.ui.system_dropdown_open = false;
                        if app.flyout.ui.open_app_dropdown.as_deref() == Some(&key) {
                            app.flyout.ui.open_app_dropdown = None;
                        } else {
                            app.flyout.ui.open_app_dropdown = Some(key);
                        }
                        let snap = app.audio.snapshot();
                        app.flyout.reposition(&snap, app.tray.get_icon_rect());
                        app.flyout.render(&snap);
                    }
                    HitTarget::AppOutputOption(key, dev_id) => {
                        app.flyout.ui.open_app_dropdown = None;
                        app.audio.set_group_output_device(key, dev_id);
                        let snap = app.audio.snapshot();
                        app.flyout.reposition(&snap, app.tray.get_icon_rect());
                        app.flyout.render(&snap);
                    }
                    HitTarget::MoreSettings => {
                        open_windows_sound_settings();
                    }
                    HitTarget::OptionsMenu => {
                        app.flyout.menu_open = true;
                        let cmd = show_native_context_menu(hwnd, false);
                        app.flyout.menu_open = false;
                        handle_menu_command(app, cmd);
                    }
                    HitTarget::None => {
                        if app.flyout.ui.system_dropdown_open || app.flyout.ui.open_app_dropdown.is_some() {
                            app.flyout.ui.system_dropdown_open = false;
                            app.flyout.ui.open_app_dropdown = None;
                            let snap = app.audio.snapshot();
                            app.flyout.reposition(&snap, app.tray.get_icon_rect());
                            app.flyout.render(&snap);
                        }
                    }
                }
                handled = true;
            }
            WM_LBUTTONUP => {
                if app.flyout.end_slider_drag() {
                    let snap = app.audio.snapshot();
                    app.flyout.render(&snap);
                    handled = true;
                }
            }
            WM_MOUSEWHEEL => {
                // Only scroll the Apps list vertically — NEVER change volume with the wheel!
                if let Some(layout) = &app.flyout.layout {
                    let max_scroll = (layout.total_apps_height - layout.apps_viewport_rect.height()).max(0.0);
                    if max_scroll > 0.5 {
                        let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                        app.flyout.ui.scroll_offset =
                            (app.flyout.ui.scroll_offset - (delta / 120.0) * 42.0).clamp(0.0, max_scroll);
                        let snap = app.audio.snapshot();
                        app.flyout.render(&snap);
                    }
                }
                handled = true;
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                handled = true;
                result = LRESULT(0);
            }
            _ => {}
        }
    });

    if handled {
        result
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn handle_menu_command(app: &mut AppState, cmd: u32) {
    match cmd {
        IDM_OPEN => {
            app.audio.refresh();
            let snap = app.audio.snapshot();
            app.flyout.show(&snap, app.tray.get_icon_rect());
        }
        IDM_MORE_SETTINGS => open_windows_sound_settings(),
        IDM_AUTOSTART => {
            let next = !autostart::is_enabled();
            autostart::set_enabled(next);
        }
        IDM_EXIT => {
            app.flyout.hide();
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(app.hwnd);
            }
        }
        _ => {}
    }
}

fn open_windows_sound_settings() {
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:apps-volume"),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::audio::policy::{format_swd_device_id, parse_mm_device_id, AudioPolicyRouter};
    use super::audio::{
        clean_display_name, compute_group_muted, compute_group_volume, compute_grouping_key,
        AudioDeviceInfo, AudioEngine, AudioStateSnapshot, SessionSnapshot, SYSTEM_SOUNDS_KEY,
    };
    use super::ui::layout::{FlyoutLayout, HitTarget, UiState};

    #[test]
    fn grouping_and_display_name() {
        let sys = SessionSnapshot {
            pid: 0,
            is_system_sounds: true,
            display_name: "@%SystemRoot%\\System32\\AudioSrv.Dll,-202".into(),
            exe_path: None,
            icon_path: None,
            volume: 0.8,
            is_muted: false,
        };
        assert_eq!(compute_grouping_key(&sys), SYSTEM_SOUNDS_KEY);
        assert_eq!(clean_display_name(&sys), "System sounds");

        let d1 = SessionSnapshot {
            pid: 10,
            is_system_sounds: false,
            display_name: "discord".into(),
            exe_path: Some(r"C:\Apps\Discord.exe".into()),
            icon_path: None,
            volume: 0.4,
            is_muted: true,
        };
        let d2 = SessionSnapshot {
            pid: 20,
            is_system_sounds: false,
            display_name: "".into(),
            exe_path: Some(r"c:\apps\discord.exe".into()),
            icon_path: None,
            volume: 0.9,
            is_muted: false,
        };
        assert_eq!(compute_grouping_key(&d1), compute_grouping_key(&d2));
        assert_eq!(clean_display_name(&d1), "Discord");
        assert!((compute_group_volume(&[d1.clone(), d2.clone()]) - 0.9).abs() < 0.001);
        assert!(!compute_group_muted(&[d1, d2]));
    }

    #[test]
    fn swd_device_id_roundtrip() {
        let mm = "{0.0.0.00000000}.{11111111-2222-3333-4444-555555555555}";
        let swd = format_swd_device_id(mm);
        assert!(swd.starts_with(r"\\?\SWD#MMDEVAPI#"));
        assert_eq!(parse_mm_device_id(&swd).as_deref(), Some(mm));
        assert_eq!(parse_mm_device_id(""), None);
    }

    #[test]
    fn layout_hit_testing() {
        let snap = AudioStateSnapshot {
            output_devices: vec![AudioDeviceInfo {
                id: "dev1".into(),
                name: "Speakers".into(),
                is_default: true,
            }],
            default_device_name: "Speakers".into(),
            master_volume: 0.5,
            is_master_muted: false,
            app_groups: vec![],
            routing_available: true,
        };
        let mut ui = UiState::default();
        let l = FlyoutLayout::compute(&snap, &mut ui);
        assert_eq!(
            l.hit_test(l.system_dropdown_rect.left + 10.0, l.system_dropdown_rect.top + 10.0),
            HitTarget::SystemDropdown
        );
        assert_eq!(
            l.hit_test(l.master_mute_rect.left + 10.0, l.master_mute_rect.top + 10.0),
            HitTarget::MasterMute
        );
        let mid_x = (l.master_slider_rect.left + l.master_slider_rect.right) * 0.5;
        let mid_y = (l.master_slider_rect.top + l.master_slider_rect.bottom) * 0.5;
        assert_eq!(l.hit_test(mid_x, mid_y), HitTarget::MasterSlider);
        assert!((l.slider_value_from_x(l.master_slider_rect, mid_x) - 0.5).abs() < 0.02);
    }

    #[test]
    fn live_wasapi_and_policy_router_on_win11() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let router = AudioPolicyRouter::new();
        println!("AudioPolicyRouter available={} variant={}", router.is_available(), router.variant);
        assert!(router.is_available());
        let _ = router.get_persisted_output_device(std::process::id());

        let engine = AudioEngine::new(0);
        let snap = engine.snapshot();
        println!(
            "Default='{}' master={:.0}% devices={} apps={}",
            snap.default_device_name,
            snap.master_volume * 100.0,
            snap.output_devices.len(),
            snap.app_groups.len()
        );
        for g in &snap.app_groups {
            println!(
                "  App: '{}' pid={} sys={} vol={:.0}% muted={} routed={:?}",
                g.display_name,
                g.primary_pid,
                g.is_system_sounds,
                g.volume * 100.0,
                g.is_muted,
                g.routed_device_id
            );
        }
        assert!(!snap.output_devices.is_empty());
        assert!((0.0..=1.0).contains(&snap.master_volume));
    }
}

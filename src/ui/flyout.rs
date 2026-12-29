use std::collections::HashMap;
use std::time::Instant;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_RANGE,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_HIDE,
};

use crate::audio::AudioStateSnapshot;
use crate::icons::IconCache;
use crate::theme::{apply_window_chrome, ThemePalette};
use crate::ui::layout::{FlyoutLayout, HitTarget, RectF, SliderTarget, UiState};

pub struct FlyoutRenderer {
    hwnd: HWND,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    rt_size: (u32, u32),
    rt_dpi: f32,

    fmt_header: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_body_small: IDWriteTextFormat,
    fmt_value: IDWriteTextFormat,
    fmt_icon: IDWriteTextFormat,
    fmt_icon_sm: IDWriteTextFormat,

    bitmaps: HashMap<String, ID2D1Bitmap>,
    pub icons: IconCache,
    pub theme: ThemePalette,
    pub ui: UiState,
    pub layout: Option<FlyoutLayout>,
    pub visible: bool,
    pub last_deactivated: Option<Instant>,
    pub menu_open: bool,
}

impl FlyoutRenderer {
    pub fn new(hwnd: HWND, theme: ThemePalette) -> Self {
        unsafe {
            let d2d: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .expect("D2D1CreateFactory failed");
            let dwrite: IDWriteFactory =
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                    .expect("DWriteCreateFactory failed");

            let fmt_header = make_text_format(&dwrite, w!("Segoe UI Variable Text"), 12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD);
            let fmt_body = make_text_format(&dwrite, w!("Segoe UI Variable Text"), 13.0, DWRITE_FONT_WEIGHT_NORMAL);
            let fmt_body_small = make_text_format(&dwrite, w!("Segoe UI Variable Text"), 11.5, DWRITE_FONT_WEIGHT_NORMAL);
            let fmt_value = make_text_format(&dwrite, w!("Segoe UI Variable Text"), 12.5, DWRITE_FONT_WEIGHT_NORMAL);
            let _ = fmt_value.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);

            let fmt_icon = make_icon_format(&dwrite, 15.0);
            let fmt_icon_sm = make_icon_format(&dwrite, 10.5);

            for fmt in [&fmt_header, &fmt_body, &fmt_body_small, &fmt_value] {
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                if let Ok(ellipsis) = dwrite.CreateEllipsisTrimmingSign(fmt) {
                    let _ = fmt.SetTrimming(&trimming, Some(&ellipsis));
                }
            }
            let _ = fmt_header.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = fmt_body.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = fmt_body_small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);

            Self {
                hwnd,
                d2d,
                dwrite,
                rt: None,
                rt_size: (0, 0),
                rt_dpi: 96.0,
                fmt_header,
                fmt_body,
                fmt_body_small,
                fmt_value,
                fmt_icon,
                fmt_icon_sm,
                bitmaps: HashMap::new(),
                icons: IconCache::new(),
                theme,
                ui: UiState::default(),
                layout: None,
                visible: false,
                last_deactivated: None,
                menu_open: false,
            }
        }
    }

    pub fn update_theme(&mut self, theme: ThemePalette) {
        self.theme = theme;
        apply_window_chrome(self.hwnd, &self.theme);
    }

    pub fn release_render_target(&mut self) {
        self.bitmaps.clear();
        self.rt = None;
        self.rt_size = (0, 0);
    }

    pub fn toggle(&mut self, snapshot: &AudioStateSnapshot, anchor: Option<RECT>) {
        if self.visible {
            self.hide();
            return;
        }
        if let Some(t) = self.last_deactivated {
            if t.elapsed().as_millis() < 220 {
                return;
            }
        }
        self.show(snapshot, anchor);
    }

    pub fn show(&mut self, snapshot: &AudioStateSnapshot, anchor: Option<RECT>) {
        apply_window_chrome(self.hwnd, &self.theme);
        self.reposition(snapshot, anchor);
        self.visible = true;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                    | SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.render(snapshot);
    }

    pub fn hide(&mut self) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.ui.system_dropdown_open = false;
        self.ui.open_app_dropdown = None;
        self.ui.dragging_slider = None;
        self.ui.hover_target = HitTarget::None;
        unsafe {
            let _ = ReleaseCapture();
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.release_render_target();
    }

    pub fn reposition(&mut self, snapshot: &AudioStateSnapshot, anchor: Option<RECT>) {
        let layout = FlyoutLayout::compute(snapshot, &mut self.ui);
        let dpi = unsafe { GetDpiForWindow(self.hwnd).max(96) as f32 };
        let scale = dpi / 96.0;
        let win_w = (layout.width * scale).round() as i32;
        let win_h = (layout.height * scale).round() as i32;

        let target_pt = match anchor {
            Some(r) => windows::Win32::Foundation::POINT {
                x: (r.left + r.right) / 2,
                y: (r.top + r.bottom) / 2,
            },
            None => windows::Win32::Foundation::POINT { x: 0, y: 0 },
        };

        unsafe {
            let hmon = MonitorFromPoint(target_pt, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (work_left, work_top, work_right, work_bottom) =
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    (mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom)
                } else {
                    (0, 0, 1920, 1080)
                };

            let margin = (12.0 * scale).round() as i32;
            let mut x = work_right - win_w - margin;
            let mut y = work_bottom - win_h - margin;
            x = x.clamp(work_left + margin, (work_right - win_w - margin).max(work_left + margin));
            y = y.clamp(work_top + margin, (work_bottom - win_h - margin).max(work_top + margin));

            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                win_w,
                win_h,
                if self.visible { SWP_SHOWWINDOW } else { SWP_NOACTIVATE },
            );
        }

        self.layout = Some(layout);
    }

    pub fn dip_from_px(&self, x_px: i32, y_px: i32) -> (f32, f32) {
        let dpi = unsafe { GetDpiForWindow(self.hwnd).max(96) as f32 };
        let scale = dpi / 96.0;
        (x_px as f32 / scale, y_px as f32 / scale)
    }

    pub fn begin_slider_drag(&mut self, target: SliderTarget) {
        self.ui.dragging_slider = Some(target);
        unsafe {
            let _ = SetCapture(self.hwnd);
        }
    }

    pub fn end_slider_drag(&mut self) -> bool {
        if self.ui.dragging_slider.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            true
        } else {
            false
        }
    }

    fn ensure_rt(&mut self, layout: &FlyoutLayout) -> bool {
        let dpi = unsafe { GetDpiForWindow(self.hwnd).max(96) as f32 };
        let scale = dpi / 96.0;
        let px_w = (layout.width * scale).round().max(1.0) as u32;
        let px_h = (layout.height * scale).round().max(1.0) as u32;

        if self.rt.is_none() {
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi,
                dpiY: dpi,
                ..Default::default()
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: D2D_SIZE_U {
                    width: px_w,
                    height: px_h,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            unsafe {
                match self.d2d.CreateHwndRenderTarget(&rt_props, &hwnd_props) {
                    Ok(rt) => {
                        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        self.rt = Some(rt);
                        self.rt_size = (px_w, px_h);
                        self.rt_dpi = dpi;
                        self.bitmaps.clear();
                    }
                    Err(_) => return false,
                }
            }
        } else if self.rt_size != (px_w, px_h) || (self.rt_dpi - dpi).abs() > 0.1 {
            if let Some(rt) = &self.rt {
                unsafe {
                    rt.SetDpi(dpi, dpi);
                    let _ = rt.Resize(&D2D_SIZE_U {
                        width: px_w,
                        height: px_h,
                    });
                }
                self.rt_size = (px_w, px_h);
                self.rt_dpi = dpi;
            }
        }
        true
    }

    pub fn render(&mut self, snapshot: &AudioStateSnapshot) {
        if !self.visible {
            return;
        }
        let layout = FlyoutLayout::compute(snapshot, &mut self.ui);
        if !self.ensure_rt(&layout) {
            self.layout = Some(layout);
            return;
        }

        // Pre-resolve app bitmaps before borrowing rt immutably
        let rt_clone = self.rt.clone().unwrap();
        for card in &layout.app_cards {
            if !card.is_system_sounds && !self.bitmaps.contains_key(&card.group_key) {
                if let Some(img) = self.icons.get_or_resolve(
                    &card.group_key,
                    card.primary_pid,
                    card.exe_path.as_deref(),
                    card.icon_path.as_deref(),
                    card.is_system_sounds,
                ) {
                    let props = D2D1_BITMAP_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.0,
                        dpiY: 96.0,
                    };
                    unsafe {
                        if let Ok(bmp) = rt_clone.CreateBitmap(
                            D2D_SIZE_U {
                                width: img.width,
                                height: img.height,
                            },
                            Some(img.pbgra.as_ptr() as *const _),
                            img.width * 4,
                            &props,
                        ) {
                            self.bitmaps.insert(card.group_key.clone(), bmp);
                        }
                    }
                }
            }
        }

        let theme = &self.theme;
        let ui = &self.ui;

        unsafe {
            let rt = &rt_clone;
            rt.BeginDraw();
            rt.Clear(Some(&theme.flyout_bg));

            let make_brush = |c| rt.CreateSolidColorBrush(&c, None).ok();
            let b_card = make_brush(theme.card_bg);
            let b_card_exp = make_brush(theme.card_expanded);
            let b_card_border = make_brush(theme.card_border);
            let b_divider = make_brush(theme.divider);
            let b_footer = make_brush(theme.footer_bg);
            let b_text = make_brush(theme.text_primary);
            let b_text_sec = make_brush(theme.text_secondary);
            let b_text_ter = make_brush(theme.text_tertiary);
            let b_ctrl = make_brush(theme.control_fill);
            let b_ctrl_hover = make_brush(theme.control_hover);
            let b_ctrl_border = make_brush(theme.control_border);
            let b_subtle_hover = make_brush(theme.subtle_hover);
            let b_subtle_press = make_brush(theme.subtle_pressed);
            let b_track = make_brush(theme.slider_track);
            let b_thumb_outer = make_brush(theme.thumb_outer);
            let b_thumb_border = make_brush(theme.thumb_border);
            let b_thumb_shadow = make_brush(theme.thumb_shadow);
            let b_accent = make_brush(theme.accent);
            let b_scroll = make_brush(theme.scroll_thumb);

            if let (
                Some(b_card),
                Some(b_card_exp),
                Some(b_card_border),
                Some(b_divider),
                Some(b_footer),
                Some(b_text),
                Some(b_text_sec),
                Some(b_text_ter),
                Some(b_ctrl),
                Some(b_ctrl_hover),
                Some(b_ctrl_border),
                Some(b_subtle_hover),
                Some(b_subtle_press),
                Some(b_track),
                Some(b_thumb_outer),
                Some(b_thumb_border),
                Some(b_thumb_shadow),
                Some(b_accent),
                Some(b_scroll),
            ) = (
                b_card,
                b_card_exp,
                b_card_border,
                b_divider,
                b_footer,
                b_text,
                b_text_sec,
                b_text_ter,
                b_ctrl,
                b_ctrl_hover,
                b_ctrl_border,
                b_subtle_hover,
                b_subtle_press,
                b_track,
                b_thumb_outer,
                b_thumb_border,
                b_thumb_shadow,
                b_accent,
                b_scroll,
            ) {
                // SYSTEM HEADER
                draw_text(rt, "System", &self.fmt_header, layout.system_header_rect, &b_text_sec);

                // SYSTEM CARD
                fill_round(rt, layout.system_card_rect, 7.0, &b_card);
                stroke_round(rt, layout.system_card_rect, 7.0, &b_card_border, 1.0);

                draw_text(rt, "\u{E7F5}", &self.fmt_icon, layout.system_icon_rect, &b_text_sec);

                // System output device dropdown button
                let dd_hovered = ui.hover_target == HitTarget::SystemDropdown;
                fill_round(
                    rt,
                    layout.system_dropdown_rect,
                    5.0,
                    if dd_hovered { &b_ctrl_hover } else { &b_ctrl },
                );
                stroke_round(rt, layout.system_dropdown_rect, 5.0, &b_ctrl_border, 1.0);
                let dd_text_rect = RectF::new(
                    layout.system_dropdown_rect.left + 11.0,
                    layout.system_dropdown_rect.top,
                    layout.system_dropdown_rect.right - 28.0,
                    layout.system_dropdown_rect.bottom,
                );
                draw_text(
                    rt,
                    &snapshot.default_device_name,
                    &self.fmt_body,
                    dd_text_rect,
                    &b_text,
                );
                let dd_chev = RectF::new(
                    layout.system_dropdown_rect.right - 26.0,
                    layout.system_dropdown_rect.top,
                    layout.system_dropdown_rect.right - 4.0,
                    layout.system_dropdown_rect.bottom,
                );
                let sys_chev_glyph = if ui.system_dropdown_open { "\u{E70E}" } else { "\u{E70D}" };
                draw_text(rt, sys_chev_glyph, &self.fmt_icon_sm, dd_chev, &b_text_sec);

                // Inline system device options
                for (idx, opt) in layout.system_options.iter().enumerate() {
                    let is_hover = ui.hover_target == HitTarget::SystemDeviceOption(idx);
                    if is_hover || opt.selected {
                        fill_round(rt, opt.rect, 4.0, &b_subtle_hover);
                    }
                    if opt.selected {
                        let pill = RectF::xywh(opt.rect.left + 3.0, opt.rect.top + 8.0, 3.0, 14.0);
                        fill_round(rt, pill, 1.5, &b_accent);
                    }
                    let txt = RectF::new(opt.rect.left + 12.0, opt.rect.top, opt.rect.right - 8.0, opt.rect.bottom);
                    draw_text(rt, &opt.name, &self.fmt_body, txt, &b_text);
                }

                // Master mute button + tabular value + slider
                if ui.hover_target == HitTarget::MasterMute {
                    fill_round(rt, layout.master_mute_rect, 5.0, &b_subtle_hover);
                }
                let master_glyph = volume_glyph(snapshot.master_volume, snapshot.is_master_muted);
                draw_text(rt, master_glyph, &self.fmt_icon, layout.master_mute_rect, &b_text);

                let master_pct = format!("{}", (snapshot.master_volume * 100.0).round() as i32);
                draw_tabular(
                    rt,
                    &self.dwrite,
                    &master_pct,
                    &self.fmt_value,
                    layout.master_value_rect,
                    &b_text,
                );

                draw_slider(
                    rt,
                    layout.master_slider_rect,
                    snapshot.master_volume,
                    snapshot.is_master_muted,
                    ui.hover_target == HitTarget::MasterSlider,
                    ui.dragging_slider == Some(SliderTarget::Master),
                    &b_track,
                    &b_accent,
                    &b_text_ter,
                    &b_thumb_outer,
                    &b_thumb_border,
                    &b_thumb_shadow,
                );

                // APPS HEADER
                draw_text(rt, "Apps", &self.fmt_header, layout.apps_header_rect, &b_text_sec);
                if ui.hover_target == HitTarget::ResetButton {
                    fill_round(rt, layout.reset_rect, 4.0, &b_subtle_hover);
                }
                let reset_fmt_rect = RectF::new(layout.reset_rect.left + 8.0, layout.reset_rect.top, layout.reset_rect.right - 8.0, layout.reset_rect.bottom);
                draw_text(
                    rt,
                    "Reset",
                    &self.fmt_body_small,
                    reset_fmt_rect,
                    if ui.hover_target == HitTarget::ResetButton { &b_text } else { &b_text_sec },
                );

                // APPS VIEWPORT (clipped & scrolled)
                let vp = to_d2d_rect(layout.apps_viewport_rect);
                rt.PushAxisAlignedClip(&vp, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                let dy = layout.apps_viewport_rect.top - layout.scroll_offset;

                if layout.app_cards.is_empty() {
                    let empty_r = RectF::xywh(16.0, layout.apps_viewport_rect.top + 8.0, 360.0, 22.0);
                    draw_text(rt, "No active apps playing audio", &self.fmt_body_small, empty_r, &b_text_ter);
                }

                for card in &layout.app_cards {
                    let card_r = card.card_rect.offset_y(dy);
                    fill_round(rt, card_r, 7.0, &b_card);
                    stroke_round(rt, card_r, 7.0, &b_card_border, 1.0);

                    let icon_r = card.icon_rect.offset_y(dy);
                    if let Some(bmp) = self.bitmaps.get(&card.group_key) {
                        let dst = to_d2d_rect(icon_r);
                        rt.DrawBitmap(bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                    } else {
                        draw_text(rt, "\u{E7F5}", &self.fmt_icon, icon_r, &b_text);
                    }

                    draw_text(rt, &card.display_name, &self.fmt_body, card.name_rect.offset_y(dy), &b_text);
                    if let (Some(sub), Some(sub_r)) = (&card.routing_subtitle, card.subtitle_rect) {
                        draw_text(rt, sub, &self.fmt_body_small, sub_r.offset_y(dy), &b_text_ter);
                    }

                    let mute_r = card.mute_rect.offset_y(dy);
                    if ui.hover_target == HitTarget::AppMute(card.group_key.clone()) {
                        fill_round(rt, mute_r, 5.0, &b_subtle_hover);
                    }
                    let app_glyph = volume_glyph(card.volume, card.is_muted);
                    draw_text(rt, app_glyph, &self.fmt_icon, mute_r, &b_text);

                    let pct = format!("{}", (card.volume * 100.0).round() as i32);
                    draw_tabular(
                        rt,
                        &self.dwrite,
                        &pct,
                        &self.fmt_value,
                        card.value_rect.offset_y(dy),
                        &b_text,
                    );

                    draw_slider(
                        rt,
                        card.slider_rect.offset_y(dy),
                        card.volume,
                        card.is_muted,
                        ui.hover_target == HitTarget::AppSlider(card.group_key.clone()),
                        ui.dragging_slider.as_ref() == Some(&SliderTarget::App(card.group_key.clone())),
                        &b_track,
                        &b_accent,
                        &b_text_ter,
                        &b_thumb_outer,
                        &b_thumb_border,
                        &b_thumb_shadow,
                    );

                    if let Some(exp_r) = card.expand_rect {
                        let exp_r = exp_r.offset_y(dy);
                        if ui.hover_target == HitTarget::AppExpand(card.group_key.clone()) {
                            fill_round(rt, exp_r, 5.0, &b_subtle_hover);
                        }
                        let chev = if card.is_expanded { "\u{E70E}" } else { "\u{E70D}" };
                        draw_text(rt, chev, &self.fmt_icon_sm, exp_r, &b_text_sec);
                    }

                    if let Some(drawer_r) = card.drawer_rect {
                        let drawer_r = drawer_r.offset_y(dy);
                        let dr_round = D2D1_ROUNDED_RECT {
                            rect: to_d2d_rect(drawer_r),
                            radiusX: 6.0,
                            radiusY: 6.0,
                        };
                        rt.FillRoundedRectangle(&dr_round, &b_card_exp);
                        // Divider line along top of drawer
                        rt.DrawLine(
                            D2D_POINT_2F { x: drawer_r.left + 1.0, y: drawer_r.top + 0.5 },
                            D2D_POINT_2F { x: drawer_r.right - 1.0, y: drawer_r.top + 0.5 },
                            &b_divider,
                            1.0,
                            None,
                        );
                        if let Some(lbl_r) = card.drawer_label_rect {
                            draw_text(rt, "Output device", &self.fmt_body_small, lbl_r.offset_y(dy), &b_text_sec);
                        }
                        if let Some(dd_r) = card.drawer_dropdown_rect {
                            let dd_r = dd_r.offset_y(dy);
                            let hov = ui.hover_target == HitTarget::AppOutputDropdown(card.group_key.clone());
                            fill_round(rt, dd_r, 5.0, if hov { &b_ctrl_hover } else { &b_ctrl });
                            stroke_round(rt, dd_r, 5.0, &b_ctrl_border, 1.0);
                            let txt_r = RectF::new(dd_r.left + 10.0, dd_r.top, dd_r.right - 26.0, dd_r.bottom);
                            draw_text(rt, &card.selected_device_label, &self.fmt_body, txt_r, &b_text);
                            let chev_r = RectF::new(dd_r.right - 24.0, dd_r.top, dd_r.right - 4.0, dd_r.bottom);
                            let chev = if card.dropdown_open { "\u{E70E}" } else { "\u{E70D}" };
                            draw_text(rt, chev, &self.fmt_icon_sm, chev_r, &b_text_sec);
                        }
                        for opt in &card.drawer_options {
                            let opt_r = opt.rect.offset_y(dy);
                            let hov = ui.hover_target
                                == HitTarget::AppOutputOption(
                                    card.group_key.clone(),
                                    opt.device_id.clone(),
                                );
                            if hov || opt.selected {
                                fill_round(rt, opt_r, 4.0, &b_subtle_hover);
                            }
                            if opt.selected {
                                let pill = RectF::xywh(opt_r.left + 3.0, opt_r.top + 7.0, 3.0, 14.0);
                                fill_round(rt, pill, 1.5, &b_accent);
                            }
                            let txt_r = RectF::new(opt_r.left + 12.0, opt_r.top, opt_r.right - 8.0, opt_r.bottom);
                            draw_text(rt, &opt.name, &self.fmt_body, txt_r, &b_text);
                        }
                    }
                }

                rt.PopAxisAlignedClip();

                // Thin Fluent scrollbar
                if let Some(sb_r) = layout.scrollbar_thumb_rect {
                    fill_round(rt, sb_r, 1.75, &b_scroll);
                }

                // FOOTER BAR
                let footer_d2d = to_d2d_rect(layout.footer_rect);
                rt.FillRectangle(&footer_d2d, &b_footer);
                rt.DrawLine(
                    D2D_POINT_2F { x: 0.0, y: layout.footer_rect.top + 0.5 },
                    D2D_POINT_2F { x: layout.width, y: layout.footer_rect.top + 0.5 },
                    &b_divider,
                    1.0,
                    None,
                );

                if ui.hover_target == HitTarget::MoreSettings {
                    fill_round(rt, layout.more_settings_rect, 4.0, &b_subtle_hover);
                }
                let gear_r = RectF::xywh(layout.more_settings_rect.left + 6.0, layout.more_settings_rect.top, 20.0, 28.0);
                draw_text(
                    rt,
                    "\u{E713}",
                    &self.fmt_icon_sm,
                    gear_r,
                    if ui.hover_target == HitTarget::MoreSettings { &b_text } else { &b_text_sec },
                );
                let more_txt_r = RectF::new(
                    layout.more_settings_rect.left + 29.0,
                    layout.more_settings_rect.top,
                    layout.more_settings_rect.right - 6.0,
                    layout.more_settings_rect.bottom,
                );
                draw_text(
                    rt,
                    "More volume settings",
                    &self.fmt_body_small,
                    more_txt_r,
                    if ui.hover_target == HitTarget::MoreSettings { &b_text } else { &b_text_sec },
                );

                if ui.hover_target == HitTarget::OptionsMenu {
                    fill_round(rt, layout.options_btn_rect, 5.0, &b_subtle_hover);
                }
                let _ = b_subtle_press;
                draw_text(rt, "\u{E712}", &self.fmt_icon, layout.options_btn_rect, &b_text);
            }

            let hr = rt.EndDraw(None, None);
            if hr.is_err() {
                self.release_render_target();
            }
        }

        self.layout = Some(layout);
    }
}

fn volume_glyph(volume: f32, muted: bool) -> &'static str {
    if muted || volume <= 0.005 {
        "\u{E74F}"
    } else if volume < 0.34 {
        "\u{E993}"
    } else if volume < 0.67 {
        "\u{E994}"
    } else {
        "\u{E995}"
    }
}

fn to_d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

unsafe fn fill_round(rt: &ID2D1HwndRenderTarget, r: RectF, radius: f32, brush: &ID2D1SolidColorBrush) {
    rt.FillRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(r),
            radiusX: radius,
            radiusY: radius,
        },
        brush,
    );
}

unsafe fn stroke_round(
    rt: &ID2D1HwndRenderTarget,
    r: RectF,
    radius: f32,
    brush: &ID2D1SolidColorBrush,
    width: f32,
) {
    rt.DrawRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: r.left + 0.5,
                top: r.top + 0.5,
                right: r.right - 0.5,
                bottom: r.bottom - 0.5,
            },
            radiusX: radius,
            radiusY: radius,
        },
        brush,
        width,
        None,
    );
}

unsafe fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: RectF,
    brush: &ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    rt.DrawText(
        &wide,
        fmt,
        &to_d2d_rect(rect),
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

unsafe fn draw_tabular(
    rt: &ID2D1HwndRenderTarget,
    dwrite: &IDWriteFactory,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: RectF,
    brush: &ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    if let Ok(layout) = dwrite.CreateTextLayout(&wide, fmt, rect.width(), rect.height()) {
        if let Ok(typo) = dwrite.CreateTypography() {
            let _ = typo.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            });
            let _ = layout.SetTypography(
                &typo,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: wide.len() as u32,
                },
            );
        }
        let tl: IDWriteTextLayout = layout;
        rt.DrawTextLayout(
            D2D_POINT_2F {
                x: rect.left,
                y: rect.top,
            },
            &tl,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
    } else {
        draw_text(rt, text, fmt, rect, brush);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_slider(
    rt: &ID2D1HwndRenderTarget,
    rect: RectF,
    volume: f32,
    muted: bool,
    hovered: bool,
    dragging: bool,
    b_track: &ID2D1SolidColorBrush,
    b_accent: &ID2D1SolidColorBrush,
    b_muted: &ID2D1SolidColorBrush,
    b_thumb_outer: &ID2D1SolidColorBrush,
    b_thumb_border: &ID2D1SolidColorBrush,
    b_thumb_shadow: &ID2D1SolidColorBrush,
) {
    let cy = (rect.top + rect.bottom) * 0.5;
    let thumb_pad = 9.0;
    let track_left = rect.left;
    let track_right = rect.right;
    let range_left = track_left + thumb_pad;
    let range_right = (track_right - thumb_pad).max(range_left + 1.0);
    let thumb_x = range_left + volume.clamp(0.0, 1.0) * (range_right - range_left);

    let full_track = RectF::new(track_left, cy - 2.0, track_right, cy + 2.0);
    fill_round(rt, full_track, 2.0, b_track);

    let fill_brush = if muted { b_muted } else { b_accent };
    if thumb_x > track_left + 1.0 {
        let active_track = RectF::new(track_left, cy - 2.0, thumb_x, cy + 2.0);
        fill_round(rt, active_track, 2.0, fill_brush);
    }

    // Soft thumb shadow
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: thumb_x, y: cy + 1.0 },
            radiusX: 9.5,
            radiusY: 9.5,
        },
        b_thumb_shadow,
    );

    // Outer circle
    let outer = D2D1_ELLIPSE {
        point: D2D_POINT_2F { x: thumb_x, y: cy },
        radiusX: 9.0,
        radiusY: 9.0,
    };
    rt.FillEllipse(&outer, b_thumb_outer);
    rt.DrawEllipse(&outer, b_thumb_border, 1.0, None);

    // Inner accent dot (scales smoothly like Windows 11 Settings!)
    let dot_r = if dragging {
        4.1
    } else if hovered {
        5.9
    } else {
        5.0
    };
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: thumb_x, y: cy },
            radiusX: dot_r,
            radiusY: dot_r,
        },
        fill_brush,
    );
}

unsafe fn make_text_format(
    dwrite: &IDWriteFactory,
    font_family: PCWSTR,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
) -> IDWriteTextFormat {
    dwrite
        .CreateTextFormat(
            font_family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )
        .unwrap_or_else(|_| {
            dwrite
                .CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!(""),
                )
                .expect("CreateTextFormat failed")
        })
}

unsafe fn make_icon_format(dwrite: &IDWriteFactory, size: f32) -> IDWriteTextFormat {
    let fmt = dwrite
        .CreateTextFormat(
            w!("Segoe Fluent Icons"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )
        .unwrap_or_else(|_| {
            dwrite
                .CreateTextFormat(
                    w!("Segoe MDL2 Assets"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!(""),
                )
                .expect("icon CreateTextFormat failed")
        });
    let _ = fmt.SetTextAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    fmt
}

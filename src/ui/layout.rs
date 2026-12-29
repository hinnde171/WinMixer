use std::collections::HashSet;

use crate::audio::AudioStateSnapshot;

pub const FLYOUT_WIDTH: f32 = 392.0;
pub const FLYOUT_MAX_HEIGHT: f32 = 560.0;
pub const APPS_MAX_VIEWPORT_HEIGHT: f32 = 340.0;
pub const FOOTER_HEIGHT: f32 = 40.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }

    pub fn width(&self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    pub fn height(&self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    pub fn offset_y(&self, dy: f32) -> Self {
        Self::new(self.left, self.top + dy, self.right, self.bottom + dy)
    }
}

#[derive(Default)]
pub struct UiState {
    pub system_dropdown_open: bool,
    pub expanded_apps: HashSet<String>,
    pub open_app_dropdown: Option<String>,
    pub scroll_offset: f32,
    pub hover_target: HitTarget,
    pub dragging_slider: Option<SliderTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SliderTarget {
    Master,
    App(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HitTarget {
    #[default]
    None,
    SystemDropdown,
    SystemDeviceOption(usize),
    MasterMute,
    MasterSlider,
    ResetButton,
    AppMute(String),
    AppSlider(String),
    AppExpand(String),
    AppOutputDropdown(String),
    AppOutputOption(String, Option<String>), // (group_key, mm_device_id or None for Default)
    MoreSettings,
    OptionsMenu,
}

#[derive(Clone, Debug)]
pub struct DeviceOptionLayout {
    pub rect: RectF,
    pub device_id: Option<String>,
    pub name: String,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub struct AppCardLayout {
    pub group_key: String,
    pub card_rect: RectF,
    pub icon_rect: RectF,
    pub name_rect: RectF,
    pub subtitle_rect: Option<RectF>,
    pub mute_rect: RectF,
    pub value_rect: RectF,
    pub slider_rect: RectF,
    pub expand_rect: Option<RectF>,
    pub drawer_rect: Option<RectF>,
    pub drawer_label_rect: Option<RectF>,
    pub drawer_dropdown_rect: Option<RectF>,
    pub drawer_options: Vec<DeviceOptionLayout>,
    pub display_name: String,
    pub routing_subtitle: Option<String>,
    pub selected_device_label: String,
    pub volume: f32,
    pub is_muted: bool,
    pub is_expanded: bool,
    pub dropdown_open: bool,
    pub is_system_sounds: bool,
    pub primary_pid: u32,
    pub exe_path: Option<String>,
    pub icon_path: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FlyoutLayout {
    pub width: f32,
    pub height: f32,

    pub system_header_rect: RectF,
    pub system_card_rect: RectF,
    pub system_icon_rect: RectF,
    pub system_dropdown_rect: RectF,
    pub system_options: Vec<DeviceOptionLayout>,
    pub master_mute_rect: RectF,
    pub master_value_rect: RectF,
    pub master_slider_rect: RectF,

    pub apps_header_rect: RectF,
    pub reset_rect: RectF,
    pub apps_viewport_rect: RectF,
    pub total_apps_height: f32,
    pub scroll_offset: f32,
    pub scrollbar_thumb_rect: Option<RectF>,
    pub app_cards: Vec<AppCardLayout>,

    pub footer_rect: RectF,
    pub more_settings_rect: RectF,
    pub options_btn_rect: RectF,
}

impl FlyoutLayout {
    pub fn compute(snapshot: &AudioStateSnapshot, ui: &mut UiState) -> Self {
        let pad_x = 14.0;
        let card_x = pad_x;
        let card_w = FLYOUT_WIDTH - pad_x * 2.0;

        // Shared inner column alignment across System card and all App cards
        let inner_left = card_x + 10.0;
        let inner_right = card_x + card_w - 6.0;
        let mute_w = 30.0;
        let value_w = 32.0;
        let value_gap = 8.0;
        let right_col_w = 32.0;
        let slider_left = inner_left + mute_w + value_w + value_gap;
        let slider_right = inner_right - right_col_w;

        // SYSTEM SECTION
        let sys_header_y = 14.0;
        let system_header_rect = RectF::xywh(pad_x + 2.0, sys_header_y, 120.0, 18.0);
        let sys_card_y = sys_header_y + 23.0;
        let system_icon_rect = RectF::xywh(inner_left + 4.0, sys_card_y + 11.0, 22.0, 32.0);
        let sys_dd_x = inner_left + 34.0;
        let sys_dd_w = inner_right - sys_dd_x - 6.0;
        let system_dropdown_rect = RectF::xywh(sys_dd_x, sys_card_y + 11.0, sys_dd_w, 32.0);

        let mut cursor_y = system_dropdown_rect.bottom;
        let mut system_options = Vec::new();
        if ui.system_dropdown_open && !snapshot.output_devices.is_empty() {
            cursor_y += 6.0;
            for dev in &snapshot.output_devices {
                let row = RectF::xywh(sys_dd_x, cursor_y, sys_dd_w, 30.0);
                system_options.push(DeviceOptionLayout {
                    rect: row,
                    device_id: Some(dev.id.clone()),
                    name: dev.name.clone(),
                    selected: dev.is_default,
                });
                cursor_y += 32.0;
            }
            cursor_y += 2.0;
        }

        let master_row_y = cursor_y + 10.0;
        let master_mute_rect = RectF::xywh(inner_left, master_row_y, mute_w, 30.0);
        let master_value_rect = RectF::xywh(inner_left + mute_w, master_row_y, value_w, 30.0);
        let master_slider_rect =
            RectF::new(slider_left, master_row_y, slider_right, master_row_y + 30.0);
        let sys_card_bottom = master_row_y + 30.0 + 11.0;
        let system_card_rect = RectF::new(card_x, sys_card_y, card_x + card_w, sys_card_bottom);

        // APPS HEADER
        let apps_header_y = system_card_rect.bottom + 14.0;
        let apps_header_rect = RectF::xywh(pad_x + 2.0, apps_header_y, 100.0, 24.0);
        let reset_rect = RectF::xywh(card_x + card_w - 50.0, apps_header_y, 50.0, 24.0);
        let viewport_top = apps_header_y + 29.0;

        // APPS LIST (in content coordinates relative to viewport_top)
        let mut app_y = 0.0f32;
        let mut app_cards = Vec::new();
        for app in &snapshot.app_groups {
            let can_route = !app.is_system_sounds && snapshot.routing_available;
            let is_expanded = can_route && ui.expanded_apps.contains(&app.group_key);
            let dd_open = is_expanded && ui.open_app_dropdown.as_deref() == Some(&app.group_key);

            let routing_subtitle = app.routed_device_id.as_deref().and_then(|rid| {
                snapshot
                    .output_devices
                    .iter()
                    .find(|d| d.id.eq_ignore_ascii_case(rid))
                    .map(|d| d.name.clone())
            });
            let selected_device_label = routing_subtitle
                .clone()
                .unwrap_or_else(|| "Default".to_string());

            let header_h = if routing_subtitle.is_some() { 34.0 } else { 20.0 };
            let card_top = app_y;
            let icon_rect = RectF::xywh(inner_left + 2.0, card_top + 9.0, 20.0, 20.0);
            let name_x = inner_left + 31.0;
            let name_w = inner_right - name_x - 6.0;
            let name_rect = RectF::xywh(name_x, card_top + 9.0, name_w, 19.0);
            let subtitle_rect = routing_subtitle
                .as_ref()
                .map(|_| RectF::xywh(name_x, card_top + 28.0, name_w, 15.0));

            let slider_row_y = card_top + 9.0 + header_h + 6.0;
            let mute_rect = RectF::xywh(inner_left, slider_row_y, mute_w, 30.0);
            let value_rect = RectF::xywh(inner_left + mute_w, slider_row_y, value_w, 30.0);
            let slider_rect =
                RectF::new(slider_left, slider_row_y, slider_right, slider_row_y + 30.0);
            let expand_rect = if can_route {
                Some(RectF::xywh(inner_right - 30.0, slider_row_y + 1.0, 28.0, 28.0))
            } else {
                None
            };

            let mut card_bottom = slider_row_y + 30.0 + 9.0;
            let mut drawer_rect = None;
            let mut drawer_label_rect = None;
            let mut drawer_dropdown_rect = None;
            let mut drawer_options = Vec::new();

            if is_expanded {
                let d_top = card_bottom;
                let d_dd_x = card_x + 104.0;
                let d_dd_w = card_x + card_w - 12.0 - d_dd_x;
                let dd_rect = RectF::xywh(d_dd_x, d_top + 9.0, d_dd_w, 30.0);
                let mut d_cursor = dd_rect.bottom;

                if dd_open {
                    d_cursor += 5.0;
                    let default_row = RectF::xywh(d_dd_x, d_cursor, d_dd_w, 28.0);
                    drawer_options.push(DeviceOptionLayout {
                        rect: default_row,
                        device_id: None,
                        name: "Default".to_string(),
                        selected: app.routed_device_id.is_none(),
                    });
                    d_cursor += 30.0;

                    for dev in &snapshot.output_devices {
                        let row = RectF::xywh(d_dd_x, d_cursor, d_dd_w, 28.0);
                        let is_sel = app
                            .routed_device_id
                            .as_deref()
                            .map(|r| r.eq_ignore_ascii_case(&dev.id))
                            .unwrap_or(false);
                        drawer_options.push(DeviceOptionLayout {
                            rect: row,
                            device_id: Some(dev.id.clone()),
                            name: dev.name.clone(),
                            selected: is_sel,
                        });
                        d_cursor += 30.0;
                    }
                }

                let d_bottom = d_cursor + 9.0;
                drawer_rect = Some(RectF::new(card_x, d_top, card_x + card_w, d_bottom));
                drawer_label_rect = Some(RectF::xywh(card_x + 12.0, d_top + 9.0, 86.0, 30.0));
                drawer_dropdown_rect = Some(dd_rect);
                card_bottom = d_bottom;
            }

            let card_rect = RectF::new(card_x, card_top, card_x + card_w, card_bottom);
            app_cards.push(AppCardLayout {
                group_key: app.group_key.clone(),
                card_rect,
                icon_rect,
                name_rect,
                subtitle_rect,
                mute_rect,
                value_rect,
                slider_rect,
                expand_rect,
                drawer_rect,
                drawer_label_rect,
                drawer_dropdown_rect,
                drawer_options,
                display_name: app.display_name.clone(),
                routing_subtitle,
                selected_device_label,
                volume: app.volume,
                is_muted: app.is_muted,
                is_expanded,
                dropdown_open: dd_open,
                is_system_sounds: app.is_system_sounds,
                primary_pid: app.primary_pid,
                exe_path: app.exe_path.clone(),
                icon_path: app.icon_path.clone(),
            });

            app_y = card_bottom + 6.0;
        }

        let total_apps_height = if app_cards.is_empty() {
            36.0
        } else {
            (app_y - 6.0).max(0.0)
        };

        let bottom_pad_before_footer = 12.0;
        let max_vp_for_window =
            (FLYOUT_MAX_HEIGHT - viewport_top - bottom_pad_before_footer - FOOTER_HEIGHT)
                .clamp(80.0, APPS_MAX_VIEWPORT_HEIGHT);
        let vp_height = total_apps_height.min(max_vp_for_window);
        let apps_viewport_rect = RectF::xywh(0.0, viewport_top, FLYOUT_WIDTH, vp_height);

        let max_scroll = (total_apps_height - vp_height).max(0.0);
        ui.scroll_offset = ui.scroll_offset.clamp(0.0, max_scroll);

        let scrollbar_thumb_rect = if max_scroll > 0.5 {
            let ratio = vp_height / total_apps_height;
            let thumb_h = (vp_height * ratio).max(28.0);
            let track_space = vp_height - thumb_h;
            let thumb_y = viewport_top + (ui.scroll_offset / max_scroll) * track_space;
            Some(RectF::xywh(FLYOUT_WIDTH - 7.0, thumb_y, 3.5, thumb_h))
        } else {
            None
        };

        let footer_top = apps_viewport_rect.bottom + bottom_pad_before_footer;
        let footer_rect = RectF::xywh(0.0, footer_top, FLYOUT_WIDTH, FOOTER_HEIGHT);
        let more_settings_rect = RectF::xywh(10.0, footer_top + 6.0, 166.0, 28.0);
        let options_btn_rect = RectF::xywh(FLYOUT_WIDTH - 38.0, footer_top + 6.0, 28.0, 28.0);

        FlyoutLayout {
            width: FLYOUT_WIDTH,
            height: footer_rect.bottom,
            system_header_rect,
            system_card_rect,
            system_icon_rect,
            system_dropdown_rect,
            system_options,
            master_mute_rect,
            master_value_rect,
            master_slider_rect,
            apps_header_rect,
            reset_rect,
            apps_viewport_rect,
            total_apps_height,
            scroll_offset: ui.scroll_offset,
            scrollbar_thumb_rect,
            app_cards,
            footer_rect,
            more_settings_rect,
            options_btn_rect,
        }
    }

    pub fn hit_test(&self, x: f32, y: f32) -> HitTarget {
        if self.system_dropdown_rect.contains(x, y) {
            return HitTarget::SystemDropdown;
        }
        for (idx, opt) in self.system_options.iter().enumerate() {
            if opt.rect.contains(x, y) {
                return HitTarget::SystemDeviceOption(idx);
            }
        }
        if self.master_mute_rect.contains(x, y) {
            return HitTarget::MasterMute;
        }
        if self.master_slider_rect.contains(x, y) {
            return HitTarget::MasterSlider;
        }
        if self.reset_rect.contains(x, y) {
            return HitTarget::ResetButton;
        }
        if self.apps_viewport_rect.contains(x, y) {
            let cy = y - self.apps_viewport_rect.top + self.scroll_offset;
            for card in &self.app_cards {
                if !card.card_rect.contains(x, cy) {
                    continue;
                }
                if card.mute_rect.contains(x, cy) {
                    return HitTarget::AppMute(card.group_key.clone());
                }
                if card.slider_rect.contains(x, cy) {
                    return HitTarget::AppSlider(card.group_key.clone());
                }
                if let Some(exp) = card.expand_rect {
                    if exp.contains(x, cy) {
                        return HitTarget::AppExpand(card.group_key.clone());
                    }
                }
                if let Some(dd) = card.drawer_dropdown_rect {
                    if dd.contains(x, cy) {
                        return HitTarget::AppOutputDropdown(card.group_key.clone());
                    }
                }
                for opt in &card.drawer_options {
                    if opt.rect.contains(x, cy) {
                        return HitTarget::AppOutputOption(
                            card.group_key.clone(),
                            opt.device_id.clone(),
                        );
                    }
                }
            }
        }
        if self.more_settings_rect.contains(x, y) {
            return HitTarget::MoreSettings;
        }
        if self.options_btn_rect.contains(x, y) {
            return HitTarget::OptionsMenu;
        }
        HitTarget::None
    }

    pub fn slider_value_from_x(&self, slider_rect: RectF, x: f32) -> f32 {
        let thumb_pad = 9.0;
        let track_left = slider_rect.left + thumb_pad;
        let track_right = (slider_rect.right - thumb_pad).max(track_left + 1.0);
        ((x - track_left) / (track_right - track_left)).clamp(0.0, 1.0)
    }

    pub fn find_slider_rect(&self, target: &SliderTarget) -> Option<RectF> {
        match target {
            SliderTarget::Master => Some(self.master_slider_rect),
            SliderTarget::App(key) => self
                .app_cards
                .iter()
                .find(|c| &c.group_key == key)
                .map(|c| c.slider_rect),
        }
    }
}

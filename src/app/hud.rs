use super::{hud_hotkey::HoldGate, log_icons::LogIcon, *};
use crate::config::HudCorner;
use eframe::egui::{
    pos2, vec2, Align, Layout, Pos2, Rect, RichText, Vec2, ViewportCommand, WindowLevel,
};

const HUD_SIZE: Vec2 = vec2(320.0, 54.0);
const EDGE_GAP: f32 = 12.0;

#[derive(Default)]
pub(super) struct Hud {
    pub pinned: bool,
    pub hotkey: HoldGate,
    pub bounds: Option<Rect>,
    restore: Option<RestoreWindow>,
}

struct RestoreWindow {
    position: Option<Pos2>,
    size: Vec2,
}

impl Hud {
    pub fn sync(&mut self, ctx: &egui::Context, frame: &eframe::Frame, corner: HudCorner) {
        if !self.pinned {
            if let Some(restore) = self.restore.take() {
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::Normal));
                ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(crate::MAIN_WINDOW_MIN.into()));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(restore.size));
                if let Some(position) = restore.position {
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(position));
                }
            }
            self.bounds = None;
            return;
        }

        let viewport = ctx.input(|input| input.viewport().clone());
        if self.restore.is_none() {
            self.restore = Some(RestoreWindow {
                position: viewport.outer_rect.map(|rect| rect.min),
                size: viewport
                    .inner_rect
                    .map(|rect| rect.size())
                    .unwrap_or(crate::MAIN_WINDOW_SIZE.into()),
            });
            ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(HUD_SIZE));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(HUD_SIZE));
        }
        let area = monitor_work_area(frame, ctx.pixels_per_point()).or_else(|| {
            viewport
                .monitor_size
                .map(|size| Rect::from_min_size(Pos2::ZERO, size))
        });
        if let Some(area) = area {
            let bounds = dock_bounds(area, corner);
            // Reposition only when the selected edge or the monitor work area changes.
            if self.bounds != Some(bounds) {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(bounds.min));
                self.bounds = Some(bounds);
            }
        }
    }
}

impl App {
    pub(super) fn pin_button(&mut self, ui: &mut egui::Ui) {
        let label = self.settings.ui_language.text(if self.hud.pinned {
            "Unpin and expand"
        } else {
            "Pin window"
        });
        if LogIcon::Pin.labelled_button(ui, label, true).clicked() {
            self.hud.pinned = !self.hud.pinned;
            self.close_quick_profile();
            self.quick_chat_open = false;
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn hud_content(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        ui.horizontal(|ui| {
            let action = if self.session.is_some() {
                LogIcon::EndConversation
            } else {
                LogIcon::StartConversation
            };
            if action.button(ui, lang, !self.stopping).clicked() {
                self.toggle_conversation();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.pin_button(ui);
                self.log_button(ui, lang);
                self.screen_button(ui);
                self.mute_button(ui, lang);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    self.hud_status(ui);
                });
            });
        });
    }

    fn hud_status(&self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        let shadow = colors
            .paper
            .gamma_multiply(0.36 * (1.0 - self.settings.window_opacity()));
        let ptt_ready = self.connected
            && !self.muted
            && !self.error
            && self.active_input_mode == InputMode::PushToTalk;
        if ptt_ready && (self.talking || !self.indicator.speaking) {
            let shortcut = self.active_shortcut.label_in(lang);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                hud_label(
                    ui,
                    RichText::new(lang.text(if self.talking {
                        "Release to send"
                    } else {
                        "Hold to speak"
                    }))
                    .size(12.0)
                    .strong(),
                    shadow,
                );
                hud_label(
                    ui,
                    RichText::new(&shortcut).size(11.0).color(colors.muted),
                    shadow,
                )
                .on_hover_text(shortcut);
            });
        } else {
            let status = if self.screen_share.sharing() && !self.error && !self.muted {
                lang.text("Sharing screen").to_owned()
            } else {
                self.status_label(lang)
            };
            hud_label(
                ui,
                RichText::new(&status).size(12.0).color(if self.error {
                    colors.error
                } else {
                    colors.ink
                }),
                shadow,
            )
            .on_hover_text(status);
        }
    }
}

fn hud_label(ui: &mut egui::Ui, text: RichText, shadow: Color32) -> egui::Response {
    let (pos, galley, response) = egui::Label::new(text)
        .truncate()
        .selectable(false)
        .layout_in_ui(ui);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), galley.text())
    });
    if !ui.is_rect_visible(response.rect) {
        return response;
    }
    let response = if galley.elided {
        response.on_hover_text(galley.text())
    } else {
        response
    };
    if shadow.a() > 0 {
        let pixel = 1.0 / ui.ctx().pixels_per_point();
        // Both passes reuse the laid-out glyphs, including any ellipsis.
        ui.painter().galley_with_override_text_color(
            pos + vec2(0.0, pixel),
            galley.clone(),
            shadow,
        );
        ui.painter().galley_with_override_text_color(
            pos + vec2(pixel, pixel),
            galley.clone(),
            shadow.gamma_multiply(0.35),
        );
    }
    ui.painter().galley(pos, galley, ui.visuals().text_color());
    response
}

fn dock_bounds(work: Rect, corner: HudCorner) -> Rect {
    let x = match corner {
        HudCorner::BottomLeft => work.left() + EDGE_GAP,
        HudCorner::BottomRight => (work.right() - EDGE_GAP - HUD_SIZE.x).max(work.left()),
    };
    Rect::from_min_size(
        pos2(x, (work.bottom() - EDGE_GAP - HUD_SIZE.y).max(work.top())),
        HUD_SIZE,
    )
}

#[cfg(windows)]
fn monitor_work_area(frame: &eframe::Frame, pixels_per_point: f32) -> Option<Rect> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    let RawWindowHandle::Win32(handle) = frame.window_handle().ok()?.as_raw() else {
        return None;
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // Work area excludes the taskbar. Coordinates can be negative on secondary monitors.
    let ok = unsafe {
        let monitor = MonitorFromWindow(handle.hwnd.get() as _, MONITOR_DEFAULTTONEAREST);
        !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0
    };
    let work = info.rcWork;
    let point = |x, y| pos2(x as f32 / pixels_per_point, y as f32 / pixels_per_point);
    ok.then(|| Rect::from_min_max(point(work.left, work.top), point(work.right, work.bottom)))
}

#[cfg(not(windows))]
fn monitor_work_area(_: &eframe::Frame, _: f32) -> Option<Rect> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docks_to_both_edges_inside_a_secondary_monitor_work_area() {
        let area = Rect::from_min_max(pos2(-1920.0, -60.0), pos2(0.0, 980.0));
        let left = dock_bounds(area, HudCorner::BottomLeft);
        let right = dock_bounds(area, HudCorner::BottomRight);
        assert_eq!(left.left(), -1908.0);
        assert_eq!(right.right(), -12.0);
        assert_eq!(left.bottom(), 968.0);
        assert_eq!(right.bottom(), left.bottom());
    }

    #[test]
    fn pin_switches_to_an_accessible_bar_and_unpin_restores_the_window() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::with_settings_and_store(
            &cc,
            Settings::default(),
            credentials::Store::empty_for_test(),
        );
        let normal_position = pos2(120.0, 270.0);
        let normal_size = Vec2::from(crate::MAIN_WINDOW_SIZE);
        let render = |app: &mut App, events| {
            let size = if app.hud.bounds.is_some() && app.hud.pinned {
                HUD_SIZE
            } else {
                normal_size
            };
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            viewport.outer_rect = Some(Rect::from_min_size(normal_position, size));
            viewport.inner_rect = viewport.outer_rect;
            viewport.monitor_size = Some(vec2(1920.0, 1040.0));
            let mut frame = eframe::Frame::_new_kittest();
            let mut output = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut frame));
            output.textures_delta.clear();
            output
        };
        let locate = |output: &egui::FullOutput, name: &str| {
            let tree = output.platform_output.accesskit_update.as_ref().unwrap();
            let (_, node) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(name))
                .unwrap_or_else(|| panic!("Missing {name}"));
            let r = node.bounds().unwrap();
            pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
        };
        let click = |app: &mut App, pos| {
            let pointer = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            render(app, vec![egui::Event::PointerMoved(pos), pointer(true)]);
            render(app, vec![pointer(false)]);
            render(app, vec![])
        };
        let commands = |output: &egui::FullOutput| {
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .clone()
        };

        let first = render(&mut app, vec![]);
        let pin_transition = click(&mut app, locate(&first, "Pin window"));
        assert!(commands(&pin_transition)
            .contains(&ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop)));
        assert!(commands(&pin_transition).contains(&ViewportCommand::InnerSize(HUD_SIZE)));
        assert!(app.hud.pinned);
        app.settings.window_opacity_percent = 15;
        let hud_frame = render(&mut app, vec![]);
        assert!(
            !hud_frame.shapes.iter().any(|shape| matches!(
                &shape.shape, egui::Shape::Rect(rect) if rect.blur_width > 0.0
            )),
            "The text shadow should not fill a rectangle behind the status"
        );
        let glyphs: Vec<_> = hud_frame
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text),
                _ => None,
            })
            .collect();
        let (shadow_index, shadow) = glyphs
            .iter()
            .enumerate()
            .find(|(_, text)| {
                text.override_text_color
                    .is_some_and(|color| (1..80).contains(&color.a()))
            })
            .expect("A faint copy of the status glyphs should serve as the shadow");
        assert!(glyphs[shadow_index + 1..].iter().any(|text| {
            text.override_text_color.is_none()
                && std::sync::Arc::ptr_eq(&text.galley, &shadow.galley)
                && shadow.pos.y > text.pos.y
        }));
        assert!(locate(&hud_frame, "Start conversation").y < HUD_SIZE.y);
        assert!(
            locate(&hud_frame, "Conversation log").x < locate(&hud_frame, "Unpin and expand").x
        );
        let restored = click(&mut app, locate(&hud_frame, "Unpin and expand"));
        assert!(commands(&restored).contains(&ViewportCommand::WindowLevel(WindowLevel::Normal)));
        assert!(commands(&restored).contains(&ViewportCommand::InnerSize(normal_size)));
        assert!(commands(&restored).contains(&ViewportCommand::OuterPosition(normal_position)));
        assert!(!app.hud.pinned);
    }
}

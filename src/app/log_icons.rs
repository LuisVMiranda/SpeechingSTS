use super::{interface_helpers::icon_colors, palette, Theme, UiLanguage, BLUE};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

mod svg {
    include!(concat!(env!("OUT_DIR"), "/toolbar_icons.rs"));
}

pub(super) const SIZE: f32 = 36.0;

#[derive(Clone, Copy)]
pub(super) enum LogIcon {
    Saved,
    Back,
    New,
    Rename,
    Delete,
    Copy,
    Download,
    Clear,
    Rewrite,
    SaveProfile,
    Profiles,
    Pin,
    StartConversation,
    EndConversation,
    MuteMicrophone,
    UnmuteMicrophone,
    ScreenShare,
    StopScreenShare,
    SaveName,
    Cancel,
}

impl LogIcon {
    fn label(self) -> &'static str {
        match self {
            Self::Saved => "Saved conversations",
            Self::Back => "Back to conversation",
            Self::New => "New conversation",
            Self::Rename => "Rename",
            Self::Delete => "Delete conversation",
            Self::Copy => "Copy",
            Self::Download => "Download",
            Self::Clear => "Clear conversation log",
            Self::Rewrite => "Rewrite and copy",
            Self::SaveProfile => "Save as profile…",
            Self::Profiles => "Instruction profiles",
            Self::Pin => "Pin window",
            Self::StartConversation => "Start conversation",
            Self::EndConversation => "End conversation",
            Self::MuteMicrophone => "Mute microphone",
            Self::UnmuteMicrophone => "Unmute microphone",
            Self::ScreenShare => "Share screen",
            Self::StopScreenShare => "Stop sharing screen",
            Self::SaveName => "Save",
            Self::Cancel => "Cancel",
        }
    }

    pub(super) fn button(
        self,
        ui: &mut egui::Ui,
        lang: UiLanguage,
        enabled: bool,
    ) -> egui::Response {
        self.labelled_button(ui, lang.text(self.label()), enabled)
    }

    pub(super) fn labelled_button(
        self,
        ui: &mut egui::Ui,
        label: &str,
        enabled: bool,
    ) -> egui::Response {
        self.render_button(ui, label, enabled, false)
            .on_hover_text(label)
            .on_disabled_hover_text(label)
    }

    pub(super) fn draw_button(
        self,
        ui: &mut egui::Ui,
        lang: UiLanguage,
        enabled: bool,
        busy: bool,
    ) -> egui::Response {
        self.render_button(
            ui,
            lang.text(if busy { "Rewriting…" } else { self.label() }),
            enabled,
            busy,
        )
    }

    fn render_button(
        self,
        ui: &mut egui::Ui,
        label: &str,
        enabled: bool,
        busy: bool,
    ) -> egui::Response {
        let (rect, response) = ui
            .add_enabled_ui(enabled, |ui| {
                ui.allocate_exact_size(Vec2::splat(SIZE), Sense::click())
            })
            .inner;
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
        let dark = ui.visuals().dark_mode;
        let accent = matches!(
            self,
            Self::Rewrite
                | Self::SaveProfile
                | Self::StartConversation
                | Self::UnmuteMicrophone
                | Self::StopScreenShare
        );
        let (mut fill, mut ink) = icon_colors(accent, dark, response.hovered());
        if accent && response.hovered() {
            fill = Color32::from_rgb(25, 80, 190);
        }
        if matches!(self, Self::Delete | Self::EndConversation) {
            ink = palette(if dark { Theme::Dark } else { Theme::Light }).error;
        }
        if !enabled && !busy {
            let paper = ui.visuals().panel_fill;
            fill = paper.lerp_to_gamma(fill, 0.5);
            ink = paper.lerp_to_gamma(ink, 0.48);
        }
        let painter = ui.painter();
        painter.rect_filled(rect, 8, fill);
        if response.has_focus() {
            let focus = if dark {
                Color32::from_rgb(160, 204, 255)
            } else {
                BLUE
            };
            painter.rect_stroke(
                rect.expand(2.0),
                10,
                Stroke::new(1.5, focus),
                StrokeKind::Outside,
            );
        }
        if busy {
            egui::Spinner::new()
                .color(ink)
                .paint_at(ui, rect.shrink(9.0));
        } else {
            self.paint(painter, rect.center(), ink);
        }
        response
    }

    fn paint(self, painter: &Painter, center: Pos2, color: Color32) {
        let stroke = Stroke::new(1.55, color);
        let point = |(x, y)| center + Vec2::new(x, y);
        let path = |points: &[(f32, f32)]| {
            painter.add(egui::Shape::line(
                points.iter().copied().map(point).collect(),
                stroke,
            ));
        };
        let paths = |lines: &[&[(f32, f32)]]| {
            for points in lines {
                path(points);
            }
        };
        let box_outline = |a, b, radius| {
            painter.rect_stroke(
                Rect::from_min_max(point(a), point(b)),
                radius,
                stroke,
                StrokeKind::Middle,
            );
        };
        match self {
            Self::Saved => {
                path(&[
                    (-8., 6.),
                    (-8., -6.),
                    (-2., -6.),
                    (0., -4.),
                    (8., -4.),
                    (8., 6.),
                    (-8., 6.),
                ]);
                path(&[(-5., 0.), (5., 0.)]);
            }
            Self::Back => {
                path(&[(-1., -5.), (-6., 0.), (-1., 5.)]);
                path(&[(-6., 0.), (7., 0.)]);
            }
            Self::New => {
                path(&[
                    (-8., -6.),
                    (8., -6.),
                    (8., 5.),
                    (-2., 5.),
                    (-8., 8.),
                    (-8., -6.),
                ]);
                path(&[(-3., -0.5), (3., -0.5)]);
                path(&[(0., -3.5), (0., 2.5)]);
            }
            Self::Rename => paths(svg::PENCIL),
            Self::Delete => paths(svg::TRASH),
            Self::Copy => {
                path(&[(-6., 4.), (-8., 4.), (-8., -8.), (4., -8.), (4., -6.)]);
                box_outline((-4., -4.), (8., 8.), 2);
            }
            Self::Download => {
                path(&[(0., -8.), (0., 3.)]);
                path(&[(-4., -1.), (0., 3.), (4., -1.)]);
                path(&[(-8., 4.), (-8., 8.), (8., 8.), (8., 4.)]);
            }
            Self::Clear => {
                path(&[
                    (-8., 1.),
                    (1., -8.),
                    (8., -1.),
                    (-1., 8.),
                    (-3., 8.),
                    (-8., 3.),
                    (-8., 1.),
                ]);
                path(&[(-4., -3.), (3., 4.)]);
                path(&[(-1., 8.), (8., 8.)]);
            }
            Self::Rewrite => {
                path(&[(-8., -5.), (-2., -5.)]);
                path(&[(-8., 0.), (-1., 0.)]);
                path(&[(-8., 5.), (8., 5.)]);
                path(&[
                    (4., -9.),
                    (5.3, -5.3),
                    (9., -4.),
                    (5.3, -2.7),
                    (4., 1.),
                    (2.7, -2.7),
                    (-1., -4.),
                    (2.7, -5.3),
                    (4., -9.),
                ]);
            }
            Self::SaveProfile => paths(svg::PROFILE_COPY),
            Self::Profiles => paths(svg::PROFILES),
            Self::Pin => paths(svg::PIN),
            Self::StartConversation | Self::MuteMicrophone => paths(svg::HUD_MICROPHONE),
            Self::UnmuteMicrophone => paths(svg::HUD_MICROPHONE_OFF),
            Self::EndConversation => box_outline((-5.5, -5.5), (5.5, 5.5), 2),
            Self::ScreenShare => paths(svg::SCREEN_SHARE),
            Self::StopScreenShare => {
                box_outline((-8.0, -7.0), (8.0, 4.0), 1);
                painter.rect_filled(
                    Rect::from_min_max(point((-2.5, -4.0)), point((2.5, 1.0))),
                    1,
                    color,
                );
                path(&[(0., 4.), (0., 8.)]);
                path(&[(-4., 8.), (4., 8.)]);
            }
            Self::SaveName => paths(svg::CHECK),
            Self::Cancel => paths(svg::CLOSE),
        }
    }
}

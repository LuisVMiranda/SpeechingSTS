use super::{
    interface_helpers::{icon_button, Icon},
    *,
};
use crate::screen_capture::{self, Crop, Display, PREVIEW_EDGE};
use eframe::egui::{
    pos2, vec2, ColorImage, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle,
    ViewportId,
};
use image::RgbImage;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

const FRAME_INTERVAL: Duration = Duration::from_secs(1);
const HIDE_DELAY: Duration = Duration::from_millis(350);
const DEFAULT_OUTPUT_EDGE: u32 = 1280;

#[derive(Default)]
pub(super) struct ScreenShare {
    open: bool,
    pub caption_focused: bool,
    displays: Vec<Display>,
    selected: usize,
    preview: Option<TextureHandle>,
    crop: Option<Crop>,
    drag_start: Option<[f32; 2]>,
    output_edge: u32,
    caption: String,
    job: Option<Job>,
    delivery: Option<Receiver<bool>>,
    live: Option<Live>,
    active: Option<Arc<AtomicBool>>,
    feedback: Option<&'static str>,
}

enum Job {
    Preview(Receiver<Result<RgbImage, &'static str>>),
    Frame(Receiver<Result<Vec<u8>, &'static str>>),
}

struct Live {
    display: Display,
    crop: Crop,
    edge: u32,
    caption: Option<String>,
    first_frame_sent: bool,
    next_frame_at: Instant,
}

impl Live {
    fn take_caption(&mut self) -> Option<String> {
        // Gemini processes video and text independently. Put a frame on the
        // stream before the caption can prompt a response.
        self.first_frame_sent.then(|| self.caption.take()).flatten()
    }
}

impl ScreenShare {
    fn open(displays: Vec<Display>) -> Self {
        let mut share = Self {
            open: true,
            displays,
            output_edge: DEFAULT_OUTPUT_EDGE,
            ..Self::default()
        };
        share.refresh();
        share
    }

    pub(super) fn sharing(&self) -> bool {
        self.live.is_some()
    }

    pub fn end(&mut self) {
        if let Some(active) = self.active.take() {
            active.store(false, Ordering::Release);
        }
        *self = Self::default();
    }

    fn area(&self) -> Crop {
        self.crop.unwrap_or(Crop::FULL)
    }

    fn refresh(&mut self) {
        let Some(display) = self.displays.get(self.selected).copied() else {
            return;
        };
        self.feedback = None;
        self.preview = None;
        self.caption_focused = false;
        self.drag_start = None;
        self.job = Some(Job::Preview(capture_job(move || {
            std::thread::sleep(HIDE_DELAY);
            screen_capture::capture(display, Crop::FULL, PREVIEW_EDGE)
        })));
    }

    fn start_live(&mut self) {
        if self.preview.is_none() || self.job.is_some() {
            return;
        }
        let Some(display) = self.displays.get(self.selected).copied() else {
            return;
        };
        let caption = self.caption.trim();
        self.live = Some(Live {
            display,
            crop: self.area(),
            edge: self.output_edge,
            caption: (!caption.is_empty()).then(|| caption.to_owned()),
            first_frame_sent: false,
            next_frame_at: Instant::now() + HIDE_DELAY,
        });
        self.active = Some(Arc::new(AtomicBool::new(true)));
        self.open = false;
        self.caption_focused = false;
    }

    fn poll_delivery(&mut self) {
        let Some(delivery) = &self.delivery else {
            return;
        };
        let sent = match delivery.try_recv() {
            Ok(sent) => sent,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => false,
        };
        self.delivery = None;
        if !sent {
            self.failure("Gemini did not receive the screen frame.");
        } else if let Some(live) = &mut self.live {
            live.first_frame_sent = true;
            live.next_frame_at = Instant::now() + FRAME_INTERVAL;
        }
    }

    fn failure(&mut self, message: &'static str) {
        if self.live.take().is_some() {
            self.open = true;
        }
        if let Some(active) = self.active.take() {
            active.store(false, Ordering::Release);
        }
        self.feedback = Some(message);
    }
}

impl App {
    pub(super) fn screen_button_visible(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.screen_supported)
    }

    pub(super) fn screen_button(&mut self, ui: &mut egui::Ui) {
        if !self.screen_button_visible() {
            return;
        }
        let lang = self.settings.ui_language;
        let sharing = self.screen_share.sharing();
        let icon = if sharing {
            Icon::StopScreenShare
        } else {
            Icon::ScreenShare
        };
        if ui
            .add_enabled_ui(self.connected && !self.stopping, |ui| {
                icon_button(ui, icon, sharing, lang).on_hover_text(lang.text(if sharing {
                    "Stop sharing screen"
                } else {
                    "Share screen"
                }))
            })
            .inner
            .clicked()
        {
            if sharing {
                self.screen_share.end();
            } else if self.screen_share.open {
                ui.ctx()
                    .send_viewport_cmd_to(share_viewport(), egui::ViewportCommand::Focus);
            } else {
                self.screen_share = ScreenShare::open(screen_capture::displays());
            }
        }
    }

    pub(super) fn update_screen_share(&mut self, ctx: &egui::Context) {
        if !self.connected || self.stopping || !self.screen_button_visible() {
            self.screen_share.end();
            return;
        }
        self.screen_share.poll_delivery();
        self.poll_screen_capture(ctx);
        let share = &mut self.screen_share;
        if share.job.is_some() || share.delivery.is_some() {
            return;
        }
        if let Some(live) = share
            .live
            .as_ref()
            .filter(|live| live.next_frame_at <= Instant::now())
        {
            let (display, crop, edge) = (live.display, live.crop, live.edge);
            share.job = Some(Job::Frame(capture_job(move || {
                screen_capture::encode(&screen_capture::capture(display, crop, edge)?)
            })));
        }
    }

    fn poll_screen_capture(&mut self, ctx: &egui::Context) {
        let share = &mut self.screen_share;
        match share.job.take() {
            Some(Job::Preview(rx)) => match capture_result(&rx) {
                Some(Ok(image)) => {
                    let color = ColorImage::from_rgb(
                        [image.width() as usize, image.height() as usize],
                        image.as_raw(),
                    );
                    let texture = ctx.load_texture(
                        "screen-sharing-preview",
                        color,
                        egui::TextureOptions::LINEAR,
                    );
                    share.preview = Some(texture);
                    ctx.send_viewport_cmd_to(share_viewport(), egui::ViewportCommand::Focus);
                }
                Some(Err(error)) => share.failure(error),
                None => share.job = Some(Job::Preview(rx)),
            },
            Some(Job::Frame(rx)) => match capture_result(&rx) {
                Some(Ok(jpeg)) => {
                    let caption = share.live.as_mut().and_then(Live::take_caption);
                    let delivery = self.session.as_ref().zip(share.active.as_ref()).and_then(
                        |(session, active)| session.send_screen(jpeg, caption, Arc::clone(active)),
                    );
                    share.delivery = delivery;
                    if share.delivery.is_none() {
                        share.failure("Gemini did not receive the screen frame.");
                    }
                }
                Some(Err(error)) => share.failure(error),
                None => share.job = Some(Job::Frame(rx)),
            },
            None => {}
        }
    }

    pub(super) fn screen_share_panel(&mut self, ctx: &egui::Context) {
        self.screen_share.caption_focused = false;
        if !self.screen_share.open {
            return;
        }
        let lang = self.settings.ui_language;
        let hidden = matches!(self.screen_share.job, Some(Job::Preview(_)));
        let mut close = false;
        ctx.show_viewport_immediate(
            share_viewport(),
            egui::ViewportBuilder::default()
                .with_title(lang.text("Share screen"))
                .with_inner_size([660.0, 620.0])
                .with_min_inner_size([440.0, 480.0])
                .with_visible(!hidden),
            |child, _| {
                close = child.input(|input| input.viewport().close_requested());
                self.screen_share_editor(child);
            },
        );
        if close {
            self.screen_share.end();
        }
    }

    fn screen_share_editor(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        let share = &mut self.screen_share;
        let frame = egui::Frame::new()
            .fill(colors.paper)
            .inner_margin(egui::Margin::same(18));
        let mut start = false;
        if share.preview.is_some() {
            egui::Panel::bottom("screen-share-caption")
                .resizable(false)
                .show_separator_line(false)
                .default_size(140.0)
                .frame(frame)
                .show(ui, |ui| {
                    share.caption_control(ui, lang, colors.muted);
                    ui.add_space(4.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        start = ui
                            .add_enabled(
                                !self.talking,
                                egui::Button::new(
                                    RichText::new(lang.text("Start sharing")).color(Color32::WHITE),
                                )
                                .fill(BLUE)
                                .min_size(vec2(116.0, 30.0)),
                            )
                            .clicked();
                    });
                });
        }
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.visuals_mut().hyperlink_color = if self.settings.theme == crate::config::Theme::Dark
            {
                Color32::from_rgb(127, 188, 255)
            } else {
                BLUE
            };
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.label(
                    RichText::new(
                        lang.text("Preview stays on this computer until you start sharing."),
                    )
                    .size(12.0)
                    .color(colors.muted),
                );
                ui.add_space(8.0);
                ui.add_enabled_ui(share.job.is_none(), |ui| share.source_control(ui, lang));
                if let Some(message) = share.feedback {
                    ui.label(
                        RichText::new(lang.text(message))
                            .size(12.0)
                            .color(colors.error),
                    );
                }
                if share.preview.is_some() {
                    ui.add_space(8.0);
                    share.preview_control(ui, lang);
                }
            });
        });
        if start {
            share.start_live();
        }
    }
}

impl ScreenShare {
    fn source_control(&mut self, ui: &mut egui::Ui, lang: UiLanguage) {
        if self.displays.is_empty() {
            ui.label(lang.text("No displays are available to share."));
            return;
        }
        let previous = self.selected;
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(lang.text("Display"));
            let title = |index: usize, d: &Display| {
                format!(
                    "{} · {} × {}",
                    lang.format("Display {0}", &(index + 1).to_string()),
                    d.width,
                    d.height
                )
            };
            egui::ComboBox::from_id_salt("share-display")
                .selected_text(title(self.selected, &self.displays[self.selected]))
                .show_ui(ui, |ui| {
                    for (index, display) in self.displays.iter().enumerate() {
                        ui.selectable_value(&mut self.selected, index, title(index, display));
                    }
                })
                .response
                .labelled_by(label.id);
            if previous != self.selected {
                self.crop = None;
                self.refresh();
                return;
            }
            if ui
                .link(lang.text(if self.preview.is_some() {
                    "Refresh preview"
                } else {
                    "Retry preview"
                }))
                .clicked()
            {
                self.refresh();
            }
        });
    }

    fn preview_control(&mut self, ui: &mut egui::Ui, lang: UiLanguage) {
        ui.label(
            RichText::new(lang.text("Drag on the preview to select part of the screen."))
                .size(12.0),
        );
        let Some(preview) = &self.preview else { return };
        let native = preview.size_vec2();
        let width = ui.available_width();
        let controls_height = if width < 480.0 { 82.0 } else { 42.0 };
        let max_height =
            (ui.clip_rect().bottom() - ui.cursor().top() - controls_height).clamp(96.0, 280.0);
        let size = native * (width / native.x).min(max_height / native.y);
        let response = ui
            .allocate_ui_with_layout(
                vec2(width, size.y),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Image::new((preview.id(), size))
                            .alt_text(lang.text("Screen preview"))
                            .sense(Sense::drag()),
                    )
                },
            )
            .inner;
        let rect = response.rect;
        let normalize = |p: Pos2| {
            [
                (p.x - rect.left()) / rect.width(),
                (p.y - rect.top()) / rect.height(),
            ]
        };
        if response.drag_started() {
            self.drag_start = ui
                .input(|input| input.pointer.press_origin())
                .map(normalize);
        }
        if let Some(crop) = self
            .drag_start
            .zip(response.interact_pointer_pos())
            .and_then(|(start, point)| Crop::between(start, normalize(point)))
        {
            self.crop = Some(crop);
        }
        if response.drag_stopped() {
            self.drag_start = None;
        }
        if let Some(crop) = self.crop {
            paint_selection(ui, rect, crop);
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.crop.is_some(),
                    egui::Button::new(lang.text("Full display")),
                )
                .clicked()
            {
                self.crop = None;
            }
            ui.add(
                egui::Slider::new(&mut self.output_edge, 480..=PREVIEW_EDGE)
                    .text(lang.text("Max edge")),
            );
            let display = self.displays[self.selected];
            let (w, h) = self
                .area()
                .output_size(display.width, display.height, self.output_edge);
            ui.label(format!("{w} × {h} px"));
        });
    }

    fn caption_control(&mut self, ui: &mut egui::Ui, lang: UiLanguage, muted: Color32) {
        let label = ui.label(RichText::new(lang.text("Caption (optional)")).strong());
        let response = ui
            .add(
                egui::TextEdit::multiline(&mut self.caption)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .char_limit(2000)
                    .hint_text(
                        RichText::new(lang.text("What should Gemini look at?")).color(muted),
                    ),
            )
            .labelled_by(label.id);
        self.caption_focused =
            response.has_focus() && ui.input(|input| input.viewport().focused == Some(true));
    }
}

fn paint_selection(ui: &egui::Ui, rect: Rect, crop: Crop) {
    let point = |x, y| rect.min + vec2(x * rect.width(), y * rect.height());
    let selected = Rect::from_min_max(point(crop.left, crop.top), point(crop.right, crop.bottom));
    let shade = Color32::from_black_alpha(120);
    for outside in [
        Rect::from_min_max(rect.min, pos2(rect.right(), selected.top())),
        Rect::from_min_max(pos2(rect.left(), selected.bottom()), rect.max),
        Rect::from_min_max(
            pos2(rect.left(), selected.top()),
            pos2(selected.left(), selected.bottom()),
        ),
        Rect::from_min_max(
            pos2(selected.right(), selected.top()),
            pos2(rect.right(), selected.bottom()),
        ),
    ] {
        ui.painter().rect_filled(outside, 0, shade);
    }
    ui.painter().rect_stroke(
        selected,
        0,
        Stroke::new(2.0, Color32::WHITE),
        StrokeKind::Inside,
    );
}

fn share_viewport() -> ViewportId {
    ViewportId::from_hash_of("screen-share")
}

fn capture_job<T: Send + 'static>(
    capture: impl FnOnce() -> Result<T, &'static str> + Send + 'static,
) -> Receiver<Result<T, &'static str>> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("screen-share".into())
        .spawn(move || {
            let _ = tx.send(capture());
        });
    rx
}

fn capture_result<T>(rx: &Receiver<Result<T, &'static str>>) -> Option<Result<T, &'static str>> {
    match rx.try_recv() {
        Ok(result) => Some(result),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => Some(Err(screen_capture::CAPTURE_ERROR)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_share_requests_only_a_local_full_display_preview() {
        let mut share = ScreenShare::open(vec![Display::synthetic(1920, 1080)]);
        assert!(share.open);
        assert_eq!(share.area(), Crop::FULL);
        assert!(matches!(share.job, Some(Job::Preview(_))));
        share.start_live();
        assert!(share.active.is_none());
        assert!(!share.sharing());
    }

    #[test]
    fn sharing_editor_has_one_start_action_and_sends_caption_after_first_frame() {
        use egui::accesskit::{Action, ActionData, ActionRequest, Role};

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::with_settings_and_store(
            &cc,
            Settings::default(),
            credentials::Store::empty_for_test(),
        );
        let pixels = vec![90, 140, 120].repeat(16 * 9);
        let texture = ctx.load_texture(
            "synthetic-preview",
            ColorImage::from_rgb([16, 9], &pixels),
            egui::TextureOptions::LINEAR,
        );
        app.screen_share = ScreenShare {
            open: true,
            displays: vec![Display::synthetic(1920, 1080)],
            output_edge: DEFAULT_OUTPUT_EDGE,
            preview: Some(texture),
            caption: "  What is on the screen?  ".into(),
            ..Default::default()
        };
        let draw = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(660.0, 620.0))),
                    events,
                    ..Default::default()
                },
                |ui| app.screen_share_editor(ui),
            );
            output.textures_delta.clear();
            output.platform_output.accesskit_update.take().unwrap()
        };
        let tree = draw(&mut app, Vec::new());
        for label in [
            "Screen preview",
            "Caption (optional)",
            "Full display",
            "1280 × 720 px",
        ] {
            assert!(
                tree.nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(label) || node.value() == Some(label)),
                "Missing {label}"
            );
        }
        let buttons: Vec<_> = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Button && !node.is_disabled())
            .collect();
        assert_eq!(buttons.len(), 1);
        let (start, node) = buttons[0];
        assert_eq!(node.label(), Some("Start sharing"));
        assert!(
            node.bounds().unwrap().y1 <= 620.0,
            "Share button must fit on initial view"
        );
        assert!(app.screen_share.active.is_none());

        let bounds = tree
            .nodes
            .iter()
            .find_map(|(_, node)| {
                (node.label() == Some("Screen preview"))
                    .then(|| node.bounds())
                    .flatten()
            })
            .unwrap();
        let point = |fraction: f64| {
            pos2(
                (bounds.x0 + (bounds.x1 - bounds.x0) * fraction) as f32,
                (bounds.y0 + (bounds.y1 - bounds.y0) * fraction) as f32,
            )
        };
        let mouse = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(point(0.25)),
                mouse(point(0.25), true),
            ],
        );
        draw(&mut app, vec![egui::Event::PointerMoved(point(0.75))]);
        draw(&mut app, vec![mouse(point(0.75), false)]);
        let crop = app.screen_share.area();
        assert!((crop.left - 0.25).abs() < 0.01 && (crop.right - 0.75).abs() < 0.01);
        let slider = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Slider)
            .unwrap()
            .0;
        draw(
            &mut app,
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::SetValue,
                target_tree: tree.tree_id,
                target_node: slider,
                data: Some(ActionData::NumericValue(800.0)),
            })],
        );
        assert_eq!(app.screen_share.output_edge, 800);

        draw(
            &mut app,
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target_tree: tree.tree_id,
                target_node: *start,
                data: None,
            })],
        );
        let share = &mut app.screen_share;
        assert!(!share.open);
        let live = share.live.as_mut().unwrap();
        assert_eq!(live.crop, crop);
        assert_eq!(live.edge, 800);
        assert_eq!(live.take_caption(), None);
        let (sent, delivery) = mpsc::channel();
        share.delivery = Some(delivery);
        sent.send(true).unwrap();
        let before_ack = Instant::now();
        share.poll_delivery();
        let live = share.live.as_mut().unwrap();
        assert!(live.next_frame_at >= before_ack + FRAME_INTERVAL);
        assert_eq!(
            live.take_caption().as_deref(),
            Some("What is on the screen?")
        );
        assert_eq!(live.take_caption(), None);

        let flag = Arc::clone(share.active.as_ref().unwrap());
        assert!(flag.load(Ordering::Acquire));
        share.end();
        assert!(!share.sharing() && !flag.load(Ordering::Acquire));
    }
}

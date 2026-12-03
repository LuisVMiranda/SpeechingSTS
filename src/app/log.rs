use super::interface_helpers::chat_title;
use super::log_icons::{LogIcon, SIZE};
use super::*;
use eframe::egui::{RichText, ViewportBuilder, ViewportId};

const RENAME_INPUT_ID: &str = "log-rename-input";

impl App {
    pub(super) fn log_panel(&mut self, ctx: &egui::Context) {
        if !self.log_open {
            return;
        }
        let mut close = false;
        let mut position = None;
        let mut selected_id = None;
        let lang = self.settings.ui_language;
        let mut builder = ViewportBuilder::default()
            .with_title(lang.text("Speeching conversation log"))
            .with_inner_size([440.0, 500.0])
            .with_min_inner_size([320.0, 300.0]);
        if let Some(pos) = self.log_placement.position(self.window_positions.log) {
            builder = builder.with_position(pos);
        }
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of("conversation-log"),
            builder,
            |child, _| {
                close = child.input(|input| input.viewport().close_requested());
                position = child.input(|input| {
                    input
                        .viewport()
                        .outer_rect
                        .map(|rect| [rect.left(), rect.top()])
                });
                self.log_window(child, &mut selected_id);
            },
        );
        if let Some(id) = selected_id {
            self.select_chat(&id);
        }
        if let Some(pos) = position {
            if self.window_positions.log != Some(pos) {
                self.window_positions.log = Some(pos);
                self.positions_dirty = true;
            }
        }
        if close {
            self.log_open = false;
            self.log_placement.reset();
            self.delete_confirm = false;
            self.rename_active = false;
            self.save_positions();
        }
    }

    fn log_window(&mut self, ctx: &mut egui::Ui, selected_id: &mut Option<String>) {
        let colors = palette(self.settings.theme);
        egui::Panel::top("log-header")
            .frame(
                egui::Frame::new()
                    .fill(colors.paper)
                    .inner_margin(egui::Margin {
                        left: 18,
                        right: 18,
                        top: 16,
                        bottom: 8,
                    }),
            )
            .show(ctx, |ui| self.log_header(ui));
        if !self.library_open {
            egui::Panel::bottom("log-actions")
                .frame(
                    egui::Frame::new()
                        .fill(colors.paper)
                        .inner_margin(egui::Margin {
                            left: 18,
                            right: 18,
                            top: 8,
                            bottom: 14,
                        }),
                )
                .show(ctx, |ui| {
                    if !self.log_feedback.is_empty() {
                        ui.label(
                            RichText::new(self.settings.ui_language.message(&self.log_feedback))
                                .size(12.0)
                                .color(colors.muted),
                        );
                    }
                    self.log_actions(ui);
                    self.rewrite_feedback(ui);
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(colors.paper)
                    .inner_margin(egui::Margin {
                        left: 18,
                        right: 18,
                        top: 6,
                        bottom: 4,
                    }),
            )
            .show(ctx, |ui| {
                ui.add_space(4.0);
                if self.library_open {
                    self.log_library(ui, selected_id);
                } else {
                    self.log_transcript(ui);
                }
            });
        self.delete_confirmation(ctx);
    }

    fn log_header(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        let heading = if self.library_open {
            lang.text("Saved conversations")
        } else if let Some(chat) = &self.selected_chat {
            chat_title(chat, lang)
        } else {
            lang.text("Conversation log")
        };
        ui.add(
            egui::Label::new(RichText::new(heading).size(21.0).strong().color(colors.ink))
                .truncate(),
        )
        .on_hover_text(heading);
        ui.add_space(6.0);
        self.log_toolbar(ui);
        if !self.library_open && self.rename_active {
            self.log_rename_controls(ui);
        }
    }

    fn log_toolbar(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let was_in_library = self.library_open;
        let idle = self.session.is_none();
        ui.horizontal(|ui| {
            self.log_library_toggle(ui, was_in_library, idle);
            if LogIcon::New.button(ui, lang, idle).clicked() {
                self.new_chat();
            }
            if !was_in_library && !self.library_open && self.selected_chat.is_some() {
                let (divider, _) =
                    ui.allocate_exact_size(egui::vec2(1.0, SIZE), egui::Sense::hover());
                ui.painter().vline(
                    divider.center().x,
                    divider.top() + 7.0..=divider.bottom() - 7.0,
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
                self.log_manage_chat(ui, idle && !self.rename_active);
            }
        });
    }

    fn log_library_toggle(&mut self, ui: &mut egui::Ui, in_library: bool, idle: bool) {
        let lang = self.settings.ui_language;
        if in_library {
            if LogIcon::Back.button(ui, lang, true).clicked() {
                self.library_open = false;
            }
        } else if LogIcon::Saved.button(ui, lang, idle).clicked() {
            self.refresh_library();
            self.library_open = true;
            self.rename_active = false;
        }
    }

    fn log_manage_chat(&mut self, ui: &mut egui::Ui, enabled: bool) {
        let lang = self.settings.ui_language;
        if LogIcon::Rename.button(ui, lang, enabled).clicked() {
            if let Some(chat) = &self.selected_chat {
                self.rename_draft = chat_title(chat, lang).to_owned();
                self.rename_active = true;
                self.log_feedback.clear();
                ui.ctx()
                    .memory_mut(|memory| memory.request_focus(egui::Id::new(RENAME_INPUT_ID)));
            }
        }
        if LogIcon::Delete.button(ui, lang, enabled).clicked() {
            self.delete_confirm = true;
        }
    }

    fn log_rename_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        ui.horizontal(|ui| {
            let width =
                (ui.available_width() - 2.0 * (SIZE + ui.spacing().item_spacing.x) - 8.0).max(80.0);
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.rename_draft)
                    .id(egui::Id::new(RENAME_INPUT_ID))
                    .char_limit(100)
                    .desired_width(width)
                    .hint_text(lang.text("Conversation name")),
            );
            let has_name = !self.rename_draft.trim().is_empty();
            if LogIcon::SaveName.button(ui, lang, has_name).clicked()
                || (response.lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    && has_name)
            {
                self.rename_chat();
            }
            if LogIcon::Cancel.button(ui, lang, true).clicked() {
                self.rename_active = false;
            }
        });
    }

    fn log_library(&mut self, ui: &mut egui::Ui, selected_id: &mut Option<String>) {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        ui.add(
            egui::TextEdit::singleline(&mut self.library_query)
                .hint_text(lang.text("Search saved conversations"))
                .desired_width(f32::INFINITY),
        );
        self.conversation_sort_control(ui, "log-chat-sort");
        ui.add_space(8.0);
        if !self.library_warning.is_empty() {
            ui.label(
                RichText::new(lang.message(&self.library_warning))
                    .size(12.0)
                    .color(colors.error),
            );
        }
        let matching = self.library_search.matching(
            &self.library,
            &self.library_query,
            lang,
            self.conversation_view.order,
        );
        let library = &self.library;
        let selected_chat = self.selected_chat.as_ref();
        egui::ScrollArea::vertical()
            .id_salt("saved-chats")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if matching.is_empty() {
                    ui.label(
                        RichText::new(lang.text("No conversations found.")).color(colors.muted),
                    );
                }
                for index in matching {
                    let chat = &library[*index];
                    let selected = selected_chat.is_some_and(|current| current.id == chat.id);
                    if ui
                        .selectable_label(selected, chat_title(chat, lang))
                        .clicked()
                    {
                        *selected_id = Some(chat.id.clone());
                    }
                    ui.label(
                        RichText::new(format!(
                            "{} · {}",
                            lang.text(&chat.language),
                            lang.format(
                                "Last updated: {0}",
                                &date_time::full(chat.updated_at, lang)
                            )
                        ))
                        .size(11.0)
                        .color(colors.muted),
                    );
                    ui.add_space(8.0);
                }
            });
    }

    fn log_transcript(&self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        let accent = if self.settings.theme == Theme::Dark {
            Color32::from_rgb(145, 186, 255)
        } else {
            BLUE
        };
        egui::ScrollArea::vertical()
            .id_salt("transcript")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.transcript.sessions.is_empty() {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(lang.text("Your conversation log will appear here."))
                            .color(colors.muted),
                    );
                }
                if self.selected_chat.is_some() && self.session.is_none() {
                    ui.label(
                        RichText::new(lang.text(if self.history_truncated {
                            "Recent messages will be sent; older messages remain in the log."
                        } else {
                            "Previous messages will be sent to your provider when you start."
                        }))
                        .size(11.0)
                        .color(colors.muted),
                    );
                }
                for (index, session) in self.transcript.sessions.iter().enumerate() {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!(
                            "{} · {}",
                            lang.text("Conversation"),
                            format_duration(session.clock.elapsed(Instant::now()))
                        ))
                        .size(12.0)
                        .color(colors.muted),
                    );
                    for line in self
                        .transcript
                        .lines
                        .iter()
                        .filter(|line| line.session == index)
                    {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(self.transcript.speaker_name(line, lang))
                                .strong()
                                .color(accent),
                        );
                        ui.label(&line.text);
                        if !line.sources.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(lang.text("Sources"))
                                    .size(12.0)
                                    .strong()
                                    .color(colors.muted),
                            );
                            for source in &line.sources {
                                ui.hyperlink_to(
                                    RichText::new(&source.title).size(12.0).color(accent),
                                    &source.url,
                                );
                            }
                        }
                    }
                }
            });
    }

    fn log_actions(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let has_text = self.transcript.has_text();
        ui.horizontal(|ui| {
            if LogIcon::Copy.button(ui, lang, has_text).clicked() {
                ui.ctx().copy_text(self.transcript.text(lang));
                self.status = "Conversation copied".into();
                self.log_feedback = "Copied to clipboard".into();
            }
            self.rewrite_button(ui, has_text);
            if LogIcon::Download.button(ui, lang, has_text).clicked() {
                self.download_log();
            }
            if LogIcon::Clear.button(ui, lang, has_text).clicked() {
                self.transcript.clear();
                self.history_dirty = self.selected_chat.is_some();
                if self.flush_history() {
                    self.status = "Conversation log cleared".into();
                    self.log_feedback = "Conversation cleared".into();
                }
            }
        });
    }

    fn download_log(&mut self) {
        let lang = self.settings.ui_language;
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("speeching-conversation.txt")
            .add_filter(lang.text("Text file"), &["txt"])
            .save_file()
        else {
            return;
        };
        match std::fs::write(path, self.transcript.text(lang)) {
            Ok(()) => {
                self.status = "Conversation saved".into();
                self.log_feedback = self.status.clone();
            }
            Err(_) => {
                self.status = "Could not save the conversation".into();
                self.log_feedback = self.status.clone();
                self.error = true;
            }
        }
    }

    fn delete_confirmation(&mut self, ctx: &egui::Context) {
        if !self.delete_confirm {
            return;
        }
        let Some(chat) = &self.selected_chat else {
            self.delete_confirm = false;
            return;
        };
        let lang = self.settings.ui_language;
        let title = chat_title(chat, lang).to_owned();
        let mut confirmed = false;
        let mut canceled = false;
        let modal = egui::Modal::new(egui::Id::new("delete-conversation-confirmation")).show(ctx, |ui| {
            ui.set_max_width(300.0);
            ui.label(RichText::new(lang.text("Delete conversation?")).size(18.0).strong());
            ui.add_space(6.0);
            ui.label(lang.format("Delete “{0}”? This permanently removes the saved conversation from this computer.", &title));
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(lang.text("Cancel")).clicked() { canceled = true; }
                if ui.add(egui::Button::new(RichText::new(lang.text("Delete conversation")).color(Color32::WHITE)).fill(Color32::from_rgb(157, 55, 59))).clicked() { confirmed = true; }
            });
        });
        if confirmed {
            self.delete_chat();
        } else if canceled || modal.should_close() {
            self.delete_confirm = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Node, Rect, Role};

    #[test]
    fn log_has_one_accessible_row_per_action_group_at_minimum_width() {
        for (theme, lang) in [
            (Theme::Light, UiLanguage::English),
            (Theme::Dark, UiLanguage::PortugueseBrazil),
        ] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let settings = Settings {
                theme,
                ui_language: lang,
                ..Settings::default()
            };
            let mut app =
                App::with_settings_and_store(&cc, settings, credentials::Store::empty_for_test());
            let mut chat = ChatRecord::new("English".into());
            chat.rename("A new garden and a plan for the community meeting")
                .unwrap();
            chat.sessions.push(SavedSession {
                voice: "Aoede".into(),
                duration_seconds: 24,
                messages: vec![
                    MemoryMessage {
                        speaker: Speaker::User,
                        text: "What can we plant to attract pollinators?".into(),
                    },
                    MemoryMessage {
                        speaker: Speaker::Partner,
                        text: "Try a mix of local wildflowers with overlapping bloom times.".into(),
                    },
                ],
            });
            app.transcript = Transcript::from_record(&chat, Instant::now());
            app.selected_chat = Some(chat);
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 300.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw.clone(), |ui| app.log_window(ui, &mut None));
            for _ in 0..2 {
                output.append(ctx.run_ui(raw.clone(), |ui| app.log_window(ui, &mut None)));
            }
            let tree = output.platform_output.accesskit_update.take().unwrap();
            let button = |label: &str| -> &Node {
                tree.nodes
                    .iter()
                    .map(|(_, node)| node)
                    .find(|node| {
                        node.role() == Role::Button && node.label() == Some(lang.text(label))
                    })
                    .unwrap_or_else(|| panic!("Missing button {label}"))
            };
            let same_row = |labels: [&str; 4]| {
                let bounds = labels.map(|label| {
                    let node = button(label);
                    assert!(!node.is_disabled());
                    node.bounds().unwrap()
                });
                assert!(
                    bounds
                        .iter()
                        .all(|r| r.y0 == bounds[0].y0 && r.y1 == bounds[0].y1 && r.x1 <= 320.0),
                    "{bounds:?}"
                );
                assert!(
                    bounds.windows(2).all(|pair| pair[0].x1 < pair[1].x0),
                    "{bounds:?}"
                );
                bounds[0]
            };
            let header: Rect = same_row([
                "Saved conversations",
                "New conversation",
                "Rename",
                "Delete conversation",
            ]);
            let footer: Rect = same_row([
                "Copy",
                "Rewrite and copy",
                "Download",
                "Clear conversation log",
            ]);
            assert!(
                footer.y0 - header.y1 > 80.0,
                "The transcript needs space between the toolbars."
            );
            output.textures_delta.clear();
        }
    }
}

use super::{log_icons::LogIcon, *};
use crate::instruction_profiles::Selection;
use eframe::egui::RichText;

#[derive(Default)]
pub(super) struct QuickProfile {
    open: bool,
    error: Option<String>,
}

enum Choice {
    Profile(Selection),
    Manage,
}

impl App {
    pub(super) fn active_profile_name(&self) -> &str {
        let lang = self.settings.ui_language;
        match self.settings.instruction_profiles.selection() {
            Selection::Personal => lang.text("Personal instructions"),
            Selection::Off => lang.text("No extra instructions"),
            Selection::Saved(_) => self
                .settings
                .instruction_profiles
                .selected_name()
                .unwrap_or_default(),
        }
    }

    pub(super) fn close_quick_profile(&mut self) {
        self.quick_profile = QuickProfile::default();
    }

    pub(super) fn quick_profile_button(
        &mut self,
        ui: &mut egui::Ui,
        save: impl FnOnce(&Settings) -> Result<(), String>,
    ) {
        let lang = self.settings.ui_language;
        let label = lang.format("Instruction profiles: {0}", self.active_profile_name());
        let response = LogIcon::Profiles.labelled_button(ui, &label, true);
        if response.clicked() {
            self.quick_profile.open = !self.quick_profile.open;
            self.quick_profile.error = None;
            self.quick_chat_open = false;
        }

        let mut open = self.quick_profile.open;
        let mut choice = None;
        egui::Popup::from_response(&response)
            .open_bool(&mut open)
            .align(egui::RectAlign::BOTTOM_END)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(236.0)
            .gap(5.0)
            .frame(
                egui::Frame::popup(ui.style())
                    .corner_radius(10.0)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(|ui| choice = self.quick_profile_menu(ui));

        self.quick_profile.open = open;
        if let Some(choice) = choice {
            match choice {
                Choice::Manage => {
                    self.settings_open = true;
                    self.settings_section = SettingsSection::Instructions;
                    self.close_quick_profile();
                }
                Choice::Profile(selection) => self.apply_quick_profile(selection, save),
            }
        }
    }

    fn quick_profile_menu(&self, ui: &mut egui::Ui) -> Option<Choice> {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        let profiles = &self.settings.instruction_profiles;
        let current = profiles.selection();
        let mut choice = None;
        ui.set_min_width(216.0);
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.label(
            RichText::new(lang.text("Instruction profiles"))
                .size(14.0)
                .strong(),
        );
        ui.label(
            RichText::new(lang.text("Applies to the next conversation."))
                .size(12.0)
                .color(colors.muted),
        );
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(144.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut option = |ui: &mut egui::Ui, selection, label: &str| {
                    if ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            egui::Button::selectable(current == selection, label).truncate(),
                        )
                        .on_hover_text(label)
                        .clicked()
                    {
                        choice = Some(Choice::Profile(selection));
                    }
                };
                for (selection, key) in [
                    (Selection::Personal, "Personal instructions"),
                    (Selection::Off, "No extra instructions"),
                ] {
                    option(ui, selection, lang.text(key));
                }
                if profiles.names().len() > 0 {
                    ui.separator();
                }
                for (index, name) in profiles.names().enumerate() {
                    option(ui, Selection::Saved(index), name);
                }
            });
        ui.separator();
        if let Some(error) = &self.quick_profile.error {
            ui.label(
                RichText::new(lang.text("Could not save the instruction profile."))
                    .size(12.0)
                    .color(colors.error),
            )
            .on_hover_text(error);
        }
        if ui.link(lang.text("Manage profiles…")).clicked() {
            choice = Some(Choice::Manage);
        }
        choice
    }

    fn apply_quick_profile(
        &mut self,
        selection: Selection,
        save: impl FnOnce(&Settings) -> Result<(), String>,
    ) {
        let previous = self.settings.instruction_profiles.selection();
        if previous != selection {
            self.settings.instruction_profiles.select(selection);
            if let Err(error) = save(&self.settings) {
                self.settings.instruction_profiles.select(previous);
                self.quick_profile.error = Some(error);
                return;
            }
            self.instruction_ui = Default::default();
        }
        self.close_quick_profile();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn profile_icon_fits_with_the_main_toolbar_in_both_display_modes() {
        for minimal in [false, true] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let settings = Settings {
                minimal,
                ..Settings::default()
            };
            let mut app =
                App::with_settings_and_store(&cc, settings, credentials::Store::empty_for_test());
            let mut frame = eframe::Frame::_new_kittest();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 330.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(&mut app, ui, &mut frame),
            );
            let tree = output.platform_output.accesskit_update.take().unwrap();
            output.textures_delta.clear();
            let bounds = |label| {
                tree.nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap()
            };
            let log = bounds("Conversation log");
            let profiles = bounds("Instruction profiles: Personal instructions");
            let settings = bounds("Settings");
            assert!(log.x1 < profiles.x0 && profiles.x1 < settings.x0 && settings.x1 < 320.0);
            assert_eq!(profiles.y0, settings.y0);
        }
    }

    #[test]
    fn icon_switches_profile_in_the_narrow_main_window_and_recovers_from_save_failure() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut settings = Settings::default();
        settings
            .instruction_profiles
            .create("Interview coach", "Ask about my work.".into())
            .unwrap();
        settings.instruction_profiles.select(Selection::Personal);
        let mut app =
            App::with_settings_and_store(&cc, settings, credentials::Store::empty_for_test());
        let saves = Cell::new(0);

        let render = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 330.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        app.quick_profile_button(ui, |settings| {
                            assert_eq!(settings.active_instructions(), "Ask about my work.");
                            saves.set(saves.get() + 1);
                            if saves.get() == 1 {
                                Err("Mock failure".into())
                            } else {
                                Ok(())
                            }
                        });
                    });
                },
            );
            output.textures_delta.clear();
            output
        };
        let locate = |output: &egui::FullOutput, label: &str| {
            let tree = output.platform_output.accesskit_update.as_ref().unwrap();
            let (_, node) = tree
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap_or_else(|| panic!("Missing {label}"));
            let r = node.bounds().unwrap();
            assert!(
                r.x0 >= 0.0 && r.x1 <= 320.0 && r.y0 >= 0.0 && r.y1 <= 330.0,
                "{r:?}"
            );
            egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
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

        let first = render(&mut app, vec![]);
        let popup = click(
            &mut app,
            locate(&first, "Instruction profiles: Personal instructions"),
        );
        assert!(app.quick_profile.open);
        let failed = click(&mut app, locate(&popup, "Interview coach"));
        assert_eq!(
            app.settings.instruction_profiles.selection(),
            Selection::Personal
        );
        assert!(app.quick_profile.open);
        assert!(app.quick_profile.error.is_some());
        let finished = click(&mut app, locate(&failed, "Interview coach"));
        assert!(!app.settings_open);
        assert!(!app.quick_profile.open);
        assert_eq!(saves.get(), 2);
        assert_eq!(app.settings.active_instructions(), "Ask about my work.");
        locate(&finished, "Instruction profiles: Interview coach");
    }
}

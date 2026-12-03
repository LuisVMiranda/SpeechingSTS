use super::{log_icons::LogIcon, *};
use crate::instruction_profiles::{Selection, MAX_NAME_CHARS};
use eframe::egui::RichText;

#[derive(Default)]
pub(super) struct InstructionUi {
    editor: Option<NameEditor>,
    confirm_delete: bool,
}

impl InstructionUi {
    pub(super) fn naming_profile(&self) -> bool {
        self.editor.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NameAction {
    Create,
    Rename,
}

struct NameEditor {
    action: NameAction,
    name: String,
    error: Option<&'static str>,
    needs_focus: bool,
}

impl App {
    pub(super) fn instruction_settings(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        ui.label(
            RichText::new(lang.text("Instruction profiles"))
                .strong()
                .size(16.0),
        );
        ui.label(
            RichText::new(lang.text("Choose the role or guidance for your next conversation."))
                .size(12.0)
                .color(colors.muted),
        );
        ui.add_space(6.0);
        self.instruction_profile_picker(ui);
        if self.instruction_ui.editor.is_some() {
            self.instruction_name_editor(ui);
        } else {
            self.instruction_profile_actions(ui);
        }
        ui.add_space(8.0);
        let profile = self.settings.instruction_profiles.selection();
        if let Some(text) = self
            .settings
            .instruction_profiles
            .editable_text(&mut self.settings.instructions)
        {
            let label = ui.label(RichText::new(lang.text("Your instructions")).strong());
            ui.add(
                egui::TextEdit::multiline(text)
                    .id_salt((
                        "profile-instructions",
                        match profile {
                            Selection::Saved(index) => Some(index),
                            _ => None,
                        },
                    ))
                    .desired_rows(5)
                    .desired_width(f32::INFINITY)
                    .hint_text(
                        lang.text("e.g. Correct my mistakes gently and ask about everyday life"),
                    ),
            )
            .labelled_by(label.id);
        } else {
            ui.label(
                RichText::new(
                    lang.text("This conversation will use the standard practice instructions."),
                )
                .size(12.0)
                .color(colors.muted),
            );
        }
    }

    fn instruction_profile_picker(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let profiles = &self.settings.instruction_profiles;
        let label = ui.label(RichText::new(lang.text("Active profile")).strong());
        let previous = profiles.selection();
        let mut selected = previous;
        let current = self.active_profile_name();
        egui::ComboBox::from_id_salt("instruction-profile")
            .selected_text(current)
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut selected,
                    Selection::Personal,
                    lang.text("Personal instructions"),
                );
                ui.selectable_value(
                    &mut selected,
                    Selection::Off,
                    lang.text("No extra instructions"),
                );
                if profiles.names().len() > 0 {
                    ui.separator();
                }
                for (index, name) in profiles.names().enumerate() {
                    let option = Selection::Saved(index);
                    if ui
                        .add(egui::Button::selectable(selected == option, name).truncate())
                        .on_hover_text(name)
                        .clicked()
                    {
                        selected = option;
                    }
                }
            })
            .response
            .labelled_by(label.id)
            .on_hover_text(current);
        if selected != previous {
            self.settings.instruction_profiles.select(selected);
            self.instruction_ui.editor = None;
        }
    }

    fn instruction_profile_actions(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        ui.horizontal(|ui| {
            if LogIcon::SaveProfile.button(ui, lang, true).clicked() {
                self.instruction_ui.editor = Some(NameEditor {
                    action: NameAction::Create,
                    name: String::new(),
                    error: None,
                    needs_focus: true,
                });
            }
            if let Some(name) = self.settings.instruction_profiles.selected_name() {
                if LogIcon::Rename.button(ui, lang, true).clicked() {
                    self.instruction_ui.editor = Some(NameEditor {
                        action: NameAction::Rename,
                        name: name.to_owned(),
                        error: None,
                        needs_focus: true,
                    });
                }
                if LogIcon::Delete
                    .labelled_button(ui, lang.text("Delete profile"), true)
                    .clicked()
                {
                    self.instruction_ui.confirm_delete = true;
                }
            }
        });
    }

    fn instruction_name_editor(&mut self, ui: &mut egui::Ui) {
        let Some(editor) = &mut self.instruction_ui.editor else {
            return;
        };
        let lang = self.settings.ui_language;
        let label = ui.label(lang.text("Profile name"));
        let field = ui
            .add(
                egui::TextEdit::singleline(&mut editor.name)
                    .id_salt("instruction-profile-name")
                    .desired_width(f32::INFINITY)
                    .char_limit(MAX_NAME_CHARS),
            )
            .labelled_by(label.id);
        if std::mem::take(&mut editor.needs_focus) {
            field.request_focus();
        }
        if field.changed() {
            editor.error = None;
        }
        let mut apply = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let mut cancel =
            field.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape));
        ui.horizontal(|ui| {
            let label = match editor.action {
                NameAction::Create => "Create profile",
                NameAction::Rename => "Save name",
            };
            apply |= LogIcon::SaveName
                .labelled_button(ui, lang.text(label), true)
                .clicked();
            cancel |= LogIcon::Cancel.button(ui, lang, true).clicked();
        });
        if cancel {
            self.instruction_ui.editor = None;
        } else if apply {
            let result = match editor.action {
                NameAction::Create => {
                    let text = self.settings.active_instructions().to_owned();
                    self.settings
                        .instruction_profiles
                        .create(&editor.name, text)
                }
                NameAction::Rename => self
                    .settings
                    .instruction_profiles
                    .rename_selected(&editor.name),
            };
            match result {
                Ok(()) => self.instruction_ui.editor = None,
                Err(error) => {
                    editor.error = Some(error);
                    field.request_focus();
                }
            }
        }
        if let Some(error) = self
            .instruction_ui
            .editor
            .as_ref()
            .and_then(|editor| editor.error)
        {
            ui.label(
                RichText::new(lang.text(error))
                    .size(12.0)
                    .color(palette(self.settings.theme).error),
            );
        }
    }

    pub(super) fn instruction_profile_confirmation(&mut self, ctx: &egui::Context) {
        if !self.instruction_ui.confirm_delete {
            return;
        }
        let Some(name) = self.settings.instruction_profiles.selected_name() else {
            self.instruction_ui.confirm_delete = false;
            return;
        };
        let lang = self.settings.ui_language;
        let mut delete = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("delete-instruction-profile")).show(ctx, |ui| {
            ui.set_max_width(280.0);
            ui.label(
                RichText::new(lang.text("Delete instruction profile?"))
                    .strong()
                    .size(18.0),
            );
            ui.label(lang.format("Delete “{0}” and its instructions?", name));
            ui.horizontal_wrapped(|ui| {
                cancel = ui.button(lang.text("Cancel")).clicked();
                delete = ui
                    .add(
                        egui::Button::new(
                            RichText::new(lang.text("Delete profile")).color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(157, 55, 59)),
                    )
                    .clicked();
            });
        });
        if delete {
            self.settings.instruction_profiles.delete_selected();
        }
        self.instruction_ui.confirm_delete = !delete && !cancel && !modal.should_close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Role;

    #[test]
    fn create_profile_from_current_instructions_in_the_narrow_settings_layout() {
        for (theme, lang) in [
            (Theme::Light, UiLanguage::English),
            (Theme::Light, UiLanguage::Spanish),
            (Theme::Dark, UiLanguage::PortugueseBrazil),
        ] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let settings = Settings {
                theme,
                ui_language: lang,
                instructions: "Act as a debate coach.".into(),
                ..Settings::default()
            };
            let mut app =
                App::with_settings_and_store(&cc, settings, credentials::Store::empty_for_test());
            let draw = |app: &mut App, events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(296.0, 340.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| app.instruction_settings(ui),
                );
                output.textures_delta.clear();
                output
            };
            let button_position = |output: &egui::FullOutput, label: &str| {
                let update = output.platform_output.accesskit_update.as_ref().unwrap();
                let (_, button) = update
                    .nodes
                    .iter()
                    .find(|(_, node)| {
                        node.role() == Role::Button && node.label() == Some(lang.text(label))
                    })
                    .unwrap_or_else(|| panic!("Missing {label}"));
                let bounds = button.bounds().unwrap();
                assert!(
                    bounds.x0 >= 0.0 && bounds.x1 <= 296.0 && bounds.y1 <= 340.0,
                    "{bounds:?}"
                );
                egui::pos2(
                    ((bounds.x0 + bounds.x1) / 2.0) as f32,
                    ((bounds.y0 + bounds.y1) / 2.0) as f32,
                )
            };
            let click = |app: &mut App, position| {
                let pointer = |pressed| egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                draw(
                    app,
                    vec![egui::Event::PointerMoved(position), pointer(true)],
                );
                draw(app, vec![pointer(false)]);
                draw(app, vec![])
            };
            let initial = draw(&mut app, vec![]);
            let create = click(&mut app, button_position(&initial, "Save as profile…"));
            assert!(app.instruction_ui.naming_profile());
            let submit_at = button_position(&create, "Create profile");
            draw(&mut app, vec![egui::Event::Text("Debate coach".into())]);
            let saved = click(&mut app, submit_at);
            assert_eq!(
                app.settings.instruction_profiles.selected_name(),
                Some("Debate coach")
            );
            assert_eq!(app.settings.active_instructions(), "Act as a debate coach.");
            assert!(!app.instruction_ui.naming_profile());
            let create = button_position(&saved, "Save as profile…");
            let rename = button_position(&saved, "Rename");
            let remove = button_position(&saved, "Delete profile");
            assert_eq!(create.y, rename.y, "{lang:?}");
            assert_eq!(create.y, remove.y, "{lang:?}");
        }
    }
}

use super::log_icons::LogIcon;
use super::*;
use crate::{chatgpt_auth, rewrite};
use eframe::egui::RichText;
use std::{future::Future, sync::mpsc::TryRecvError};

#[derive(Default)]
pub(super) struct RewriteUi {
    rewrite_job: Option<Receiver<Result<String, &'static str>>>,
    auth_job: Option<Receiver<Result<AuthReply, &'static str>>>,
    cancel_sign_in: Option<tokio::sync::oneshot::Sender<()>>,
    feedback: Option<Feedback>,
    clipboard_retry: Option<String>,
    accounts: Option<chatgpt_auth::Accounts>,
    models: Vec<chatgpt_auth::Model>,
    auth_error: Option<&'static str>,
    plan_welcome: bool,
}

enum Feedback {
    Copied(Instant),
    Error(&'static str),
}

enum AuthAction {
    SignIn(Option<String>),
    SignOut(String),
    Select(String),
    LoadModels,
}

enum AuthReply {
    SignedIn { first_plan_connection: bool },
    Models(Vec<chatgpt_auth::Model>),
    Idle,
}

enum Credential {
    Key(String),
    ChatGpt(String),
}

impl App {
    pub(super) fn rewrite_button(&mut self, ui: &mut egui::Ui, has_text: bool) {
        let lang = self.settings.ui_language;
        let busy = self.rewrite.rewrite_job.is_some();
        let ready = has_text && !busy && !self.stopping && self.rewrite.auth_job.is_none();
        let response = LogIcon::Rewrite.draw_button(ui, lang, ready, busy);
        let disabled_hint = if busy {
            "Rewriting…"
        } else if self.stopping {
            "Wait for the conversation to finish ending."
        } else {
            "Rewrite and copy"
        };
        if response
            .on_hover_ui(|ui| {
                ui.strong(lang.text("Rewrite and copy"));
                ui.label(lang.format(
                    "Send this transcript to {0} and copy the rewrite.",
                    lang.text(self.settings.rewrite.provider.label()),
                ));
            })
            .on_disabled_hover_text(lang.text(disabled_hint))
            .clicked()
        {
            self.start_rewrite();
        }
    }

    pub(super) fn rewrite_feedback(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        if self.rewrite.rewrite_job.is_some() {
            ui.label(
                RichText::new(lang.text("Rewriting…"))
                    .size(12.0)
                    .color(colors.muted),
            );
        } else if let Some(Feedback::Copied(at)) = &self.rewrite.feedback {
            let opacity = ((3.6 - at.elapsed().as_secs_f32()) / 0.55).clamp(0.0, 1.0);
            if opacity > 0.0 {
                ui.scope(|ui| {
                    ui.set_opacity(opacity);
                    egui::Frame::new()
                        .fill(ui.visuals().selection.bg_fill)
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(lang.text("Rewrite copied to clipboard")).size(12.0),
                            )
                        });
                });
            }
            if opacity > 0.0 && opacity < 1.0 {
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            } else if opacity == 1.0 {
                ui.ctx().request_repaint_after(Duration::from_secs_f32(
                    (3.05 - at.elapsed().as_secs_f32()).max(0.0),
                ));
            }
        }
        if let Some(Feedback::Error(error)) = self.rewrite.feedback {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(lang.text(error))
                        .size(12.0)
                        .color(colors.error),
                );
                if self.rewrite.clipboard_retry.is_some()
                    && ui.small_button(lang.text("Retry copy")).clicked()
                {
                    self.finish_copy();
                } else if error == chatgpt_auth::USAGE_LIMIT {
                    ui.hyperlink_to(
                        lang.text("Manage ChatGPT usage"),
                        "https://chatgpt.com/settings/usage",
                    );
                } else if self.rewrite.clipboard_retry.is_none()
                    && ui.link(lang.text("Rewrite settings")).clicked()
                {
                    self.settings_open = true;
                    self.settings_section = SettingsSection::Rewrite;
                }
            });
        }
    }

    fn start_rewrite(&mut self) {
        self.rewrite.feedback = None;
        self.rewrite.clipboard_retry = None;
        match self.prepare_rewrite() {
            Ok((model, text, credential)) => {
                let provider = self.settings.rewrite.provider;
                self.rewrite.rewrite_job = Some(background(async move {
                    let http = rewrite::client()?;
                    let key = match credential {
                        Credential::Key(key) => key,
                        Credential::ChatGpt(id) => chatgpt_auth::access_token(&http, &id).await?,
                    };
                    rewrite::request(&http, provider, &key, &model, &text).await
                }));
            }
            Err(error) => self.rewrite.feedback = Some(Feedback::Error(error)),
        }
    }

    fn prepare_rewrite(&mut self) -> Result<(String, String, Credential), &'static str> {
        let provider = self.settings.rewrite.provider;
        let (model, credential) = if let Some(key_provider) = provider.key_provider() {
            if !self.persist_pending_keys() {
                return Err("Could not save the API key. Check Settings.");
            }
            let key = self
                .credential_store
                .load(key_provider)
                .map_err(|_| "Could not read the saved API key.")?
                .filter(|key| !key.trim().is_empty())
                .ok_or("Add an API key in Rewrite settings.")?;
            let model = match provider {
                rewrite::Provider::Gemini => &self.settings.rewrite.gemini_model,
                _ => &self.settings.rewrite.openai_model,
            };
            (model.clone(), Credential::Key(key))
        } else {
            let accounts = chatgpt_auth::accounts()?;
            let id = accounts.active.as_deref().ok_or(chatgpt_auth::RECONNECT)?;
            if !accounts
                .profiles
                .iter()
                .any(|account| account.id == id && account.sharing)
            {
                return Err(chatgpt_auth::RECONNECT);
            }
            let model = self
                .settings
                .rewrite
                .chatgpt_models
                .get(id)
                .cloned()
                .unwrap_or_default();
            (model, Credential::ChatGpt(id.to_owned()))
        };
        // The log lives in its own viewport. Events can arrive after the root
        // window's last update but before this button is clicked.
        self.drain_events();
        if self.stopping {
            return Err("Wait for the conversation to finish ending.");
        }
        let text = self.transcript.rewrite_text(self.settings.ui_language);
        rewrite::validate(&text, &model)?;
        Ok((model, text, credential))
    }

    pub(super) fn poll_rewrite(&mut self) {
        if let Some(result) = poll(&mut self.rewrite.rewrite_job) {
            match result {
                Ok(text) => {
                    self.rewrite.clipboard_retry = Some(text);
                    self.finish_copy();
                }
                Err(error) => {
                    if error == chatgpt_auth::RECONNECT {
                        self.rewrite.load_accounts();
                        self.rewrite.auth_error = Some(error);
                    }
                    self.rewrite.feedback = Some(Feedback::Error(error));
                }
            }
        }
        if let Some(result) = poll(&mut self.rewrite.auth_job) {
            self.rewrite.cancel_sign_in = None;
            self.rewrite.load_accounts();
            match result {
                Ok(AuthReply::Models(models)) => {
                    if let Some(id) = self
                        .rewrite
                        .accounts
                        .as_ref()
                        .and_then(|accounts| accounts.active.as_ref())
                    {
                        if !models.is_empty() {
                            let selected = self
                                .settings
                                .rewrite
                                .chatgpt_models
                                .entry(id.clone())
                                .or_default();
                            if !models.iter().any(|model| model.slug == *selected) {
                                *selected = models
                                    .iter()
                                    .find(|model| model.slug == rewrite::OPENAI_DEFAULT)
                                    .map_or_else(String::new, |model| model.slug.clone());
                            }
                        }
                    }
                    self.rewrite.models = models;
                }
                Ok(AuthReply::SignedIn {
                    first_plan_connection,
                }) => {
                    self.rewrite.plan_welcome |= first_plan_connection;
                    if self.rewrite.accounts.as_ref().is_some_and(|accounts| {
                        accounts.profiles.iter().any(|account| {
                            Some(&account.id) == accounts.active.as_ref() && account.sharing
                        })
                    }) {
                        self.start_auth(AuthAction::LoadModels);
                    }
                }
                Ok(AuthReply::Idle) => {}
                Err(error) => self.rewrite.auth_error = Some(error),
            }
        }
    }

    pub(super) fn plan_welcome(&mut self, ctx: &egui::Context) {
        if !self.rewrite.plan_welcome {
            return;
        }
        let lang = self.settings.ui_language;
        let mut dismissed = false;
        let modal = egui::Modal::new(egui::Id::new("chatgpt-plan-connected")).show(ctx, |ui| {
            ui.set_max_width(280.0);
            ui.label(
                RichText::new(lang.text("ChatGPT plan connected"))
                    .strong()
                    .size(18.0),
            );
            ui.label(lang.text("Rewrites with this provider use your ChatGPT plan or credits."));
            ui.hyperlink_to(
                lang.text("Manage ChatGPT usage"),
                "https://chatgpt.com/settings/usage",
            );
            dismissed = ui.button(lang.text("Got it")).clicked();
        });
        self.rewrite.plan_welcome = !dismissed && !modal.should_close();
    }

    fn finish_copy(&mut self) {
        let Some(text) = self.rewrite.clipboard_retry.as_deref() else {
            return;
        };
        self.rewrite.feedback = Some(
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
                Ok(()) => {
                    self.rewrite.clipboard_retry = None;
                    Feedback::Copied(Instant::now())
                }
                Err(_) => {
                    Feedback::Error("The rewrite is ready, but the clipboard could not be updated.")
                }
            },
        );
    }

    pub(super) fn rewrite_settings(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        ui.label(
            RichText::new(lang.text("Conversation rewrite"))
                .size(16.0)
                .strong(),
        );
        ui.label(
            RichText::new(
                lang.text("Rewrite and copy sends the current transcript to the provider below."),
            )
            .size(12.0)
            .color(colors.muted),
        );
        let idle = self.rewrite.auth_job.is_none() && self.rewrite.rewrite_job.is_none();
        let mut provider = self.settings.rewrite.provider;
        ui.add_space(5.0);
        ui.label(RichText::new(lang.text("Rewrite provider")).strong());
        ui.add_enabled_ui(idle, |ui| {
            egui::ComboBox::from_id_salt("rewrite-provider")
                .selected_text(lang.text(provider.label()))
                .show_ui(ui, |ui| {
                    for option in rewrite::Provider::ALL {
                        ui.selectable_value(&mut provider, option, lang.text(option.label()));
                    }
                });
        });
        if provider != self.settings.rewrite.provider && self.persist_pending_keys() {
            self.settings.rewrite.provider = provider;
        }
        ui.add_space(8.0);
        if let Some(key_provider) = self.settings.rewrite.provider.key_provider() {
            self.rewrite_key_settings(ui, key_provider);
        } else {
            self.chatgpt_settings(ui);
        }
    }

    fn rewrite_key_settings(&mut self, ui: &mut egui::Ui, provider: Provider) {
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        let (model, default, hint, link, url) = match provider {
            Provider::Gemini => (
                &mut self.settings.rewrite.gemini_model,
                rewrite::GEMINI_DEFAULT,
                "Gemini 3.5 Flash-Lite offers free text generation on eligible projects.",
                "Open Google AI Studio keys",
                "https://aistudio.google.com/app/api-keys",
            ),
            Provider::OpenAi => (
                &mut self.settings.rewrite.openai_model,
                rewrite::OPENAI_DEFAULT,
                "OpenAI API usage is billed to your API project.",
                "Open OpenAI API keys",
                "https://platform.openai.com/api-keys",
            ),
        };
        ui.label(RichText::new(lang.text("Rewrite model ID")).strong());
        ui.add(
            egui::TextEdit::singleline(model)
                .hint_text(default)
                .char_limit(160)
                .desired_width(f32::INFINITY),
        );
        if model != default && ui.small_button(lang.text("Use default model")).clicked() {
            *model = default.to_owned();
        }
        ui.label(
            RichText::new(lang.text(hint))
                .size(12.0)
                .color(colors.muted),
        );
        ui.separator();
        self.provider_key(ui, provider);
        ui.hyperlink_to(lang.text(link), url);
    }

    fn chatgpt_settings(&mut self, ui: &mut egui::Ui) {
        if self.rewrite.accounts.is_none() {
            self.rewrite.load_accounts();
        }
        let lang = self.settings.ui_language;
        let colors = palette(self.settings.theme);
        ui.label(
            RichText::new(lang.text(
                "Use an eligible ChatGPT plan or credits. Approve plan usage in your browser.",
            ))
            .size(12.0)
            .color(colors.muted),
        );
        ui.label(
            RichText::new(
                lang.text("Speeching stores your account and session securely on this device."),
            )
            .size(12.0)
            .color(colors.muted),
        );
        let mut action = None;
        let busy = self.rewrite.auth_job.is_some();
        let idle = !busy && self.rewrite.rewrite_job.is_none();
        ui.add_enabled_ui(idle, |ui| action = self.chatgpt_account_controls(ui));
        if let Some(action) = action {
            self.start_auth(action);
        }
        if busy {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                let browser = self.rewrite.cancel_sign_in.is_some();
                ui.label(lang.text(if browser {
                    "Finish sign-in in your browser…"
                } else {
                    "Updating ChatGPT connection…"
                }));
                if browser && ui.small_button(lang.text("Cancel")).clicked() {
                    if let Some(cancel) = self.rewrite.cancel_sign_in.take() {
                        let _ = cancel.send(());
                    }
                }
            });
        }
        if let Some(error) = self.rewrite.auth_error {
            ui.label(
                RichText::new(lang.text(error))
                    .size(12.0)
                    .color(colors.error),
            );
        }
        ui.hyperlink_to(
            lang.text("Manage ChatGPT usage"),
            "https://chatgpt.com/settings/usage",
        );
    }

    fn chatgpt_account_controls(&mut self, ui: &mut egui::Ui) -> Option<AuthAction> {
        let lang = self.settings.ui_language;
        let accounts = self.rewrite.accounts.as_ref()?;
        let active = accounts
            .profiles
            .iter()
            .find(|p| Some(&p.id) == accounts.active.as_ref());
        let mut action = None;
        if let Some(active) = active {
            ui.label(RichText::new(lang.text("ChatGPT account")).strong());
            egui::ComboBox::from_id_salt("chatgpt-rewrite-account")
                .selected_text(&active.label)
                .show_ui(ui, |ui| {
                    for account in &accounts.profiles {
                        if ui
                            .selectable_label(account.id == active.id, &account.label)
                            .clicked()
                            && account.id != active.id
                        {
                            action = Some(AuthAction::Select(account.id.clone()));
                        }
                    }
                });
            ui.label(lang.text(if active.sharing {
                "ChatGPT plan connected"
            } else if active.signed_in {
                "ChatGPT plan usage is disabled"
            } else {
                "Signed out"
            }));
            ui.horizontal_wrapped(|ui| {
                if ui.small_button(lang.text("Reconnect ChatGPT")).clicked() {
                    action = Some(AuthAction::SignIn(Some(active.id.clone())));
                }
                if active.signed_in && ui.small_button(lang.text("Sign out")).clicked() {
                    action = Some(AuthAction::SignOut(active.id.clone()));
                }
                if ui.small_button(lang.text("Add ChatGPT account")).clicked() {
                    action = Some(AuthAction::SignIn(None));
                }
            });
            if active.sharing && self.chatgpt_model_control(ui, &active.id.clone()) {
                action = Some(AuthAction::LoadModels);
            }
        } else if ui.button(lang.text("Continue with ChatGPT")).clicked() {
            action = Some(AuthAction::SignIn(None));
        }
        action
    }

    fn chatgpt_model_control(&mut self, ui: &mut egui::Ui, id: &str) -> bool {
        let lang = self.settings.ui_language;
        let selected = self
            .settings
            .rewrite
            .chatgpt_models
            .entry(id.to_owned())
            .or_default();
        ui.separator();
        ui.label(RichText::new(lang.text("Rewrite model")).strong());
        let models = &self.rewrite.models;
        if models.is_empty() {
            if !selected.is_empty() {
                ui.label(selected.as_str());
            }
        } else {
            let label = models
                .iter()
                .find(|model| model.slug == *selected)
                .map_or(lang.text("Choose a model"), |model| &model.display_name);
            egui::ComboBox::from_id_salt("chatgpt-rewrite-model")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for model in models {
                        if ui
                            .selectable_label(model.slug == *selected, &model.display_name)
                            .clicked()
                        {
                            selected.clone_from(&model.slug);
                        }
                    }
                });
        }
        ui.small_button(lang.text(if models.is_empty() {
            "Load models"
        } else {
            "Refresh models"
        }))
        .clicked()
    }

    fn start_auth(&mut self, action: AuthAction) {
        self.rewrite.auth_error = None;
        self.rewrite.models.clear();
        let (cancel, canceled) = tokio::sync::oneshot::channel();
        self.rewrite.cancel_sign_in = matches!(action, AuthAction::SignIn(_)).then_some(cancel);
        self.rewrite.auth_job = Some(background(async move {
            let http = rewrite::client()?;
            match action {
                AuthAction::SignIn(id) => {
                    return tokio::select! {
                        result = chatgpt_auth::sign_in(&http, id) => result.map(|first_plan_connection| AuthReply::SignedIn { first_plan_connection }),
                        _ = canceled => Ok(AuthReply::Idle),
                    }
                }
                AuthAction::SignOut(id) => {
                    chatgpt_auth::sign_out(&http, &id).await?;
                    return Ok(AuthReply::Idle);
                }
                AuthAction::Select(id) => chatgpt_auth::select(id)?,
                AuthAction::LoadModels => {}
            }
            let accounts = chatgpt_auth::accounts()?;
            if let Some(account) = accounts
                .profiles
                .iter()
                .find(|p| Some(&p.id) == accounts.active.as_ref() && p.sharing)
            {
                let models = chatgpt_auth::models(&http, &account.id).await?;
                if models.is_empty() {
                    return Err("No rewrite models are available on this ChatGPT account.");
                }
                return Ok(AuthReply::Models(models));
            }
            Ok(AuthReply::Idle)
        }));
    }
}

impl RewriteUi {
    fn load_accounts(&mut self) {
        match chatgpt_auth::accounts() {
            Ok(accounts) => self.accounts = Some(accounts),
            Err(error) => {
                self.accounts = Some(Default::default());
                self.auth_error = Some(error);
            }
        }
    }
}

fn background<T: Send + 'static>(
    job: impl Future<Output = Result<T, &'static str>> + Send + 'static,
) -> Receiver<Result<T, &'static str>> {
    let (sender, receiver) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("conversation-rewrite".into())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not start the rewrite task.")
                .and_then(|runtime| runtime.block_on(job));
            let _ = sender.send(result);
        });
    receiver
}

fn poll<T>(
    pending: &mut Option<Receiver<Result<T, &'static str>>>,
) -> Option<Result<T, &'static str>> {
    let result = match pending.as_ref()?.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err("Could not finish the rewrite task."),
    };
    *pending = None;
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_second_rewrite_reads_resumed_turns_already_waiting_in_the_event_queue() {
        let directory = tempfile::tempdir().unwrap();
        let mut record = ChatRecord::new("English".into());
        record.sessions.push(SavedSession {
            voice: "Aoede".into(),
            duration_seconds: 12,
            messages: vec![MemoryMessage {
                speaker: Speaker::User,
                text: "The first topic was gardening.".into(),
            }],
        });
        let store = credentials::Store::isolated(&format!("Speeching/test/rewrite/{}", record.id));
        store
            .save(Provider::Gemini, "synthetic-rewrite-key")
            .unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = App::with_settings_and_store(&cc, Settings::default(), store.clone());
        app.store = ChatStore::for_test(directory.path().to_path_buf());
        app.store.save(&record).unwrap();
        app.select_chat(&record.id);
        app.active_voice = "Aoede".into();
        app.cue_started = true;

        let (_, first_request, _) = app.prepare_rewrite().unwrap();
        let (tx, rx) = mpsc::channel();
        app.receiver = Some(rx);
        for event in [
            Event::Ready,
            Event::Transcript {
                speaker: Speaker::User,
                text: "We continued with how to plan a meeting.".into(),
                id: None,
                replace: false,
            },
            Event::Transcript {
                speaker: Speaker::Partner,
                text: "Assign each agenda item an owner.".into(),
                id: None,
                replace: false,
            },
            Event::Stopped,
        ] {
            tx.send(event).unwrap();
        }
        let (_, second_request, _) = app.prepare_rewrite().unwrap();
        store.forget(Provider::Gemini).unwrap();
        assert!(first_request.contains("The first topic was gardening."));
        assert!(!first_request.contains("agenda"));
        let old_topic = second_request
            .find("The first topic was gardening.")
            .unwrap();
        let new_topic = second_request.find("We continued with how to plan a meeting.");
        assert!(
            new_topic.is_some_and(|new_topic| new_topic > old_topic),
            "{second_request}"
        );
        assert!(
            second_request.contains("Assign each agenda item an owner."),
            "{second_request}"
        );
    }

    #[test]
    fn log_renders_progress_confirmation_and_clipboard_recovery() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::with_settings_and_store(
            &cc,
            Settings::default(),
            credentials::Store::empty_for_test(),
        );
        let (_sender, receiver) = mpsc::channel();
        app.rewrite.rewrite_job = Some(receiver);
        assert!(draw_controls(&mut app, &ctx).contains(&"Rewriting…".to_owned()));
        app.rewrite.rewrite_job = None;
        app.rewrite.feedback = Some(Feedback::Copied(Instant::now()));
        assert!(draw_controls(&mut app, &ctx).contains(&"Rewrite copied to clipboard".to_owned()));
        app.rewrite.feedback = Some(Feedback::Copied(Instant::now() - Duration::from_secs(4)));
        assert!(!draw_controls(&mut app, &ctx).contains(&"Rewrite copied to clipboard".to_owned()));
        app.rewrite.clipboard_retry = Some("Synthetic rewritten notes".into());
        app.rewrite.feedback = Some(Feedback::Error(
            "The rewrite is ready, but the clipboard could not be updated.",
        ));
        assert!(draw_controls(&mut app, &ctx).contains(&"Retry copy".to_owned()));
    }

    fn draw_controls(app: &mut App, ctx: &egui::Context) -> Vec<String> {
        fn collect(shape: &egui::Shape, labels: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => labels.push(text.galley.job.text.clone()),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, labels)),
                _ => {}
            }
        }
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(284.0, 250.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            app.rewrite_button(ui, true);
            app.rewrite_feedback(ui);
        });
        let mut labels = Vec::new();
        for shape in &output.shapes {
            collect(&shape.shape, &mut labels);
        }
        output.textures_delta.clear();
        labels
    }
}

use crate::i18n::UiLanguage;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const GEMINI_URL: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
pub const GEMINI_MODEL: &str = "gemini-4-live";
pub const OPENAI_URL: &str = "wss://api.openai.com/v1/realtime";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    Gemini,
    OpenAi,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputMode {
    #[default]
    VoiceActivated,
    PushToTalk,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HudCorner {
    BottomLeft,
    #[default]
    BottomRight,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcut {
    pub key: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}
impl Default for Shortcut {
    fn default() -> Self {
        Self {
            key: "Space".into(),
            ctrl: false,
            alt: false,
            shift: false,
        }
    }
}
impl Shortcut {
    #[cfg(test)]
    pub fn label(&self) -> String {
        self.label_in(UiLanguage::English)
    }
    pub fn label_in(&self, language: UiLanguage) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push(language.text("Shift"));
        }
        parts.push(language.text(&self.key));
        parts.join(" + ")
    }
    pub fn key(&self) -> eframe::egui::Key {
        eframe::egui::Key::from_name(&self.key).unwrap_or(eframe::egui::Key::Space)
    }
    pub fn matches(&self, modifiers: eframe::egui::Modifiers) -> bool {
        self.ctrl == modifiers.ctrl && self.alt == modifiers.alt && self.shift == modifiers.shift
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPositions {
    pub settings: Option<[f32; 2]>,
    pub log: Option<[f32; 2]>,
}
impl WindowPositions {
    fn path() -> Option<PathBuf> {
        settings_path().map(|path| path.with_file_name("window-positions.json"))
    }
    pub fn load() -> Self {
        Self::path()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("Could not locate the settings folder.")?;
        fs::create_dir_all(path.parent().ok_or("Invalid settings path.")?)
            .map_err(|e| e.to_string())?;
        fs::write(
            path,
            serde_json::to_string_pretty(self).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u8,
    pub provider: Provider,
    pub gemini_url: String,
    pub gemini_model: String,
    pub google_search: bool,
    pub google_search_model: crate::gemini_grounding::SearchModel,
    pub searxng_url: String,
    pub gemini_voice: String,
    pub openai_url: String,
    pub openai_model: String,
    pub openai_voice: String,
    pub rewrite: crate::rewrite::Options,
    pub language: String,
    pub level: String,
    pub speed: f32,
    pub fade_seconds: f32,
    pub minimal: bool,
    pub hud_corner: HudCorner,
    #[serde(alias = "hud_opacity_percent")]
    pub window_opacity_percent: u8,
    pub open_log_after_conversation: bool,
    pub instructions: String,
    pub instruction_profiles: crate::instruction_profiles::Profiles,
    pub input_mode: InputMode,
    pub noise_gate_enabled: bool,
    pub noise_gate_db: f32,
    pub theme: Theme,
    pub ui_language: UiLanguage,
    pub push_to_talk_shortcut: Shortcut,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: 5,
            provider: Provider::Gemini,
            gemini_url: GEMINI_URL.into(),
            gemini_model: GEMINI_MODEL.into(),
            google_search: false,
            google_search_model: Default::default(),
            searxng_url: String::new(),
            gemini_voice: "Aoede".into(),
            openai_url: OPENAI_URL.into(),
            openai_model: "gpt-realtime-2.1".into(),
            openai_voice: "marin".into(),
            rewrite: Default::default(),
            language: "English".into(),
            level: "Intermediate".into(),
            speed: 1.0,
            fade_seconds: 8.0,
            minimal: false,
            hud_corner: Default::default(),
            window_opacity_percent: 56,
            open_log_after_conversation: false,
            instructions: String::new(),
            instruction_profiles: Default::default(),
            input_mode: InputMode::VoiceActivated,
            noise_gate_enabled: true,
            noise_gate_db: -42.0,
            theme: Theme::Light,
            ui_language: UiLanguage::English,
            push_to_talk_shortcut: Shortcut::default(),
        }
    }
}
impl Settings {
    pub fn window_opacity(&self) -> f32 {
        f32::from(self.window_opacity_percent.clamp(15, 100)) / 100.0
    }
    pub fn active_instructions(&self) -> &str {
        self.instruction_profiles.text(&self.instructions)
    }

    pub fn save_instruction_profiles(&self) -> Result<(), String> {
        let path = settings_path().ok_or("Could not locate the settings folder.")?;
        self.save_instruction_profiles_to(&path)
    }

    fn save_instruction_profiles_to(&self, path: &Path) -> Result<(), String> {
        let mut data: serde_json::Value = match fs::read_to_string(path) {
            Ok(contents) => serde_json::from_str(&contents).map_err(|error| error.to_string())?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                serde_json::json!({"schema_version": Settings::default().schema_version})
            }
            Err(error) => return Err(error.to_string()),
        };
        let fields = data.as_object_mut().ok_or("Invalid settings file.")?;
        fields.insert("instructions".into(), serde_json::json!(self.instructions));
        fields.insert(
            "instruction_profiles".into(),
            serde_json::to_value(&self.instruction_profiles).map_err(|error| error.to_string())?,
        );
        let parent = path.parent().ok_or("Invalid settings path.")?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let mut file =
            tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
        serde_json::to_writer_pretty(&mut file, &data).map_err(|error| error.to_string())?;
        file.flush().map_err(|error| error.to_string())?;
        file.persist(path).map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn active_search_model(&self) -> Option<crate::gemini_grounding::SearchModel> {
        (self.google_search && self.supports_google_search()).then_some(self.google_search_model)
    }

    pub fn searxng_endpoint(&self) -> Result<Option<url::Url>, &'static str> {
        if self.active_search_model() == Some(crate::gemini_grounding::SearchModel::Searxng) {
            return crate::gemini_grounding::searxng_endpoint(&self.searxng_url).map(Some);
        }
        Ok(None)
    }

    pub fn supports_google_search(&self) -> bool {
        self.is_gemini_4_live()
    }

    pub fn is_gemini_4_live(&self) -> bool {
        self.provider == Provider::Gemini
            && self
                .gemini_model
                .strip_prefix("models/")
                .unwrap_or(&self.gemini_model)
                == GEMINI_MODEL
    }

    pub fn endpoint(&self) -> &str {
        match self.provider {
            Provider::Gemini => &self.gemini_url,
            Provider::OpenAi => &self.openai_url,
        }
    }
    pub fn model(&self) -> &str {
        match self.provider {
            Provider::Gemini => &self.gemini_model,
            Provider::OpenAi => &self.openai_model,
        }
    }
    pub fn voice(&self) -> &str {
        match self.provider {
            Provider::Gemini => &self.gemini_voice,
            Provider::OpenAi => &self.openai_voice,
        }
    }
    pub fn load() -> Self {
        let mut value = settings_path()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| Self::from_persisted(&s))
            .unwrap_or_default();
        value.speed = value.speed.clamp(0.7, 1.4);
        value.fade_seconds = value.fade_seconds.clamp(2.0, 30.0);
        value.window_opacity_percent = value.window_opacity_percent.clamp(15, 100);
        value.noise_gate_db = value.noise_gate_db.clamp(-65.0, -20.0);
        value
    }
    fn from_persisted(text: &str) -> Option<Self> {
        let mut data: serde_json::Value = serde_json::from_str(text).ok()?;
        if data.get("schema_version").is_none()
            && data.get("fade_seconds").and_then(|v| v.as_f64()) == Some(6.0)
        {
            data["fade_seconds"] = serde_json::json!(8.0);
        }
        if data
            .get("schema_version")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            < 4
        {
            if data
                .get("speed")
                .and_then(|v| v.as_f64())
                .is_some_and(|speed| (speed - 0.9).abs() < 0.001)
            {
                data["speed"] = serde_json::json!(0.82);
            }
            data["schema_version"] = serde_json::json!(4);
        }
        if data
            .get("schema_version")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            < 5
        {
            let model = data.get("gemini_model").and_then(|v| v.as_str());
            let endpoint = data.get("gemini_url").and_then(|v| v.as_str());
            if matches!(model, Some("gemini-3.8-live" | "models/gemini-3.8-live"))
                && endpoint.is_none_or(|url| url.trim() == GEMINI_URL)
            {
                data["gemini_model"] = serde_json::json!(GEMINI_MODEL);
            }
            data["schema_version"] = serde_json::json!(5);
        }
        serde_json::from_value(data).ok()
    }
    pub fn save(&self) -> Result<(), String> {
        if crate::languages::canonical(self.provider, &self.language).is_none() {
            return Err("Choose a supported language from the suggestions.".into());
        }
        let path = settings_path().ok_or("Could not locate the settings folder.")?;
        fs::create_dir_all(path.parent().ok_or("Invalid settings path.")?)
            .map_err(|e| e.to_string())?;
        fs::write(
            path,
            serde_json::to_string_pretty(self).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    }
}
fn settings_path() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("Speeching").join("settings.json"))
}

pub const GEMINI_VOICES: &[(&str, &str)] = &[
    ("Aoede", "Breezy"),
    ("Puck", "Upbeat"),
    ("Kore", "Firm"),
    ("Zephyr", "Bright"),
    ("Charon", "Informative"),
    ("Fenrir", "Excitable"),
    ("Leda", "Youthful"),
    ("Orus", "Firm"),
    ("Callirrhoe", "Easy-going"),
    ("Autonoe", "Bright"),
    ("Enceladus", "Breathy"),
    ("Iapetus", "Clear"),
    ("Umbriel", "Easy-going"),
    ("Algieba", "Smooth"),
    ("Despina", "Smooth"),
    ("Erinome", "Clear"),
    ("Algenib", "Gravelly"),
    ("Rasalgethi", "Informative"),
    ("Laomedeia", "Upbeat"),
    ("Achernar", "Soft"),
    ("Alnilam", "Firm"),
    ("Schedar", "Even"),
    ("Gacrux", "Mature"),
    ("Pulcherrima", "Forward"),
    ("Achird", "Friendly"),
    ("Zubenelgenubi", "Casual"),
    ("Vindemiatrix", "Gentle"),
    ("Sadachbia", "Lively"),
    ("Sadaltager", "Knowledgeable"),
    ("Sulafat", "Warm"),
];
pub const OPENAI_VOICES: &[&str] = &[
    "alloy", "ash", "ballad", "coral", "echo", "sage", "shimmer", "verse", "marin", "cedar",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_window_opacity_keeps_the_saved_hud_preference() {
        let old = Settings::from_persisted(r#"{"hud_opacity_percent":42}"#).unwrap();
        assert_eq!(old.window_opacity(), 0.42);
        let saved = serde_json::to_string(&old).unwrap();
        assert!(saved.contains("\"window_opacity_percent\":42"));
        assert_eq!(
            Settings::from_persisted(&saved).unwrap().window_opacity(),
            0.42
        );
        for (percent, expected) in [(0, 0.15), (15, 0.15), (100, 1.0), (120, 1.0)] {
            let settings = Settings {
                window_opacity_percent: percent,
                ..Settings::default()
            };
            assert_eq!(settings.window_opacity(), expected);
        }
    }

    #[test]
    fn upgrades_old_google_default_without_overwriting_custom_settings() {
        assert_eq!(Settings::default().gemini_model, GEMINI_MODEL);
        for model in ["gemini-3.8-live", "models/gemini-3.8-live"] {
            let old = serde_json::json!({"schema_version": 4, "gemini_model": model, "gemini_url": GEMINI_URL, "language": "Spanish"});
            let upgraded = Settings::from_persisted(&old.to_string()).unwrap();
            assert_eq!(upgraded.gemini_model, GEMINI_MODEL);
            assert_eq!(upgraded.language, "Spanish");
            assert_eq!(upgraded.schema_version, 5);
        }
        for (model, endpoint, version) in [
            ("custom-model", GEMINI_URL, 4),
            ("gemini-3.8-live", "wss://example.com/live", 4),
            ("gemini-3.8-live", GEMINI_URL, 5),
        ] {
            let data = serde_json::json!({"schema_version": version, "gemini_model": model, "gemini_url": endpoint});
            let settings = Settings::from_persisted(&data.to_string()).unwrap();
            assert_eq!(settings.gemini_model, model);
            assert_eq!(settings.gemini_url, endpoint);
        }
    }
    #[test]
    fn serialized_settings_never_contain_an_api_key() {
        let json = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!json.contains("api_key"));
        assert_eq!(
            serde_json::from_str::<Settings>(&json)
                .unwrap()
                .fade_seconds,
            8.0
        );
    }
    #[test]
    fn saved_roles_round_trip_without_replacing_legacy_instructions() {
        use crate::instruction_profiles::Selection;

        let mut settings = Settings::from_persisted(
            r#"{"schema_version":5,"instructions":"Correct my pronunciation gently."}"#,
        )
        .unwrap();
        assert_eq!(
            settings.active_instructions(),
            "Correct my pronunciation gently."
        );
        let profiles = &mut settings.instruction_profiles;
        profiles
            .create("Interviewer", "Ask me about my work.".into())
            .unwrap();
        profiles
            .create("Guide", "Take me through a museum.".into())
            .unwrap();
        profiles.rename_selected("Museum guide").unwrap();
        assert!(profiles
            .create(" museum GUIDE ", "duplicate".into())
            .is_err());
        profiles.select(Selection::Saved(0));
        *profiles.editable_text(&mut settings.instructions).unwrap() =
            "Ask one interview question at a time.".into();
        profiles.select(Selection::Saved(1));

        let json = serde_json::to_string(&settings).unwrap();
        let mut restored = Settings::from_persisted(&json).unwrap();
        assert_eq!(
            restored.instruction_profiles.selected_name(),
            Some("Museum guide")
        );
        assert_eq!(restored.active_instructions(), "Take me through a museum.");
        restored.instruction_profiles.select(Selection::Off);
        assert_eq!(restored.active_instructions(), "");
        restored.instruction_profiles.select(Selection::Saved(0));
        assert_eq!(
            restored.active_instructions(),
            "Ask one interview question at a time."
        );
        restored.instruction_profiles.delete_selected();
        assert_eq!(
            restored.active_instructions(),
            "Correct my pronunciation gently."
        );
        restored.instruction_profiles.select(Selection::Saved(0));
        assert_eq!(restored.active_instructions(), "Take me through a museum.");
        restored.instruction_profiles.select(Selection::Saved(99));
        assert_eq!(
            restored.active_instructions(),
            "Correct my pronunciation gently."
        );
    }

    #[test]
    fn quick_profile_saves_only_instruction_fields() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{"schema_version":5,"language":"Spanish","future_option":true}"#,
        )
        .unwrap();
        let mut settings = Settings {
            instructions: "Correct my pronunciation.".into(),
            ..Settings::default()
        };
        settings
            .instruction_profiles
            .create("Interview coach", "Ask about my work.".into())
            .unwrap();
        settings.save_instruction_profiles_to(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        let fields: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(fields["language"], "Spanish");
        assert_eq!(fields["future_option"], true);
        assert_eq!(fields["instructions"], "Correct my pronunciation.");
        assert_eq!(
            Settings::from_persisted(&saved)
                .unwrap()
                .active_instructions(),
            "Ask about my work."
        );
    }
    #[test]
    fn automatic_log_opening_is_opt_in_and_persists() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.open_log_after_conversation);
        let mut selected = Settings::default();
        selected.open_log_after_conversation = true;
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&selected).unwrap()).unwrap();
        assert!(restored.open_log_after_conversation);
    }
    #[test]
    fn old_default_fade_is_upgraded_without_resetting_other_preferences() {
        let settings =
            Settings::from_persisted(r#"{"fade_seconds":6.0,"speed":0.9,"language":"Spanish"}"#)
                .unwrap();
        assert_eq!(settings.fade_seconds, 8.0);
        assert_eq!(settings.speed, 0.82);
        assert_eq!(settings.language, "Spanish");
        assert_eq!(settings.ui_language, UiLanguage::English);
        let future = Settings::from_persisted(
            r#"{"ui_language":"UnknownFutureLanguage","language":"Spanish"}"#,
        )
        .unwrap();
        assert_eq!(future.ui_language, UiLanguage::English);
        assert_eq!(future.language, "Spanish");
        assert_eq!(
            Settings::from_persisted(r#"{"fade_seconds":12.0}"#)
                .unwrap()
                .fade_seconds,
            12.0
        );
        assert_eq!(
            Settings::from_persisted(r#"{"schema_version":3,"fade_seconds":6.0}"#)
                .unwrap()
                .fade_seconds,
            6.0
        );
    }
    #[test]
    fn theme_shortcut_and_window_positions_round_trip() {
        let mut settings = Settings::default();
        settings.theme = Theme::Dark;
        settings.ui_language = UiLanguage::PortugueseBrazil;
        settings.push_to_talk_shortcut = Shortcut {
            key: "K".into(),
            ctrl: true,
            alt: false,
            shift: true,
        };
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.theme, Theme::Dark);
        assert_eq!(restored.ui_language, UiLanguage::PortugueseBrazil);
        assert_eq!(restored.push_to_talk_shortcut.label(), "Ctrl + Shift + K");
        assert_eq!(restored.push_to_talk_shortcut.key(), eframe::egui::Key::K);
        assert!(restored
            .push_to_talk_shortcut
            .matches(eframe::egui::Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            }));
        assert!(!restored
            .push_to_talk_shortcut
            .matches(eframe::egui::Modifiers {
                ctrl: true,
                ..Default::default()
            }));
        let positions = WindowPositions {
            settings: Some([-320.0, 180.0]),
            log: Some([640.0, 250.0]),
        };
        let restored: WindowPositions =
            serde_json::from_str(&serde_json::to_string(&positions).unwrap()).unwrap();
        assert_eq!(restored, positions);
    }
}

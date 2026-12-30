use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AppCategory {
    #[serde(alias = "app", alias = "store_app")]
    Tool,
    Social,
    Media,
    Game,
    Office,
    System,
    Action,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub category: AppCategory,
    /// "file" | "uri" | "uwp" | "action"
    pub launch_kind: String,
    pub target: String,
    pub icon_data_url: Option<String>,
    #[serde(default)]
    pub has_icon: bool,
    pub aliases: Vec<String>,
    pub pinyin_full: String,
    pub pinyin_initials: String,
    pub use_count: u32,
    pub last_used: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpeechEngineKind {
    #[serde(alias = "local_sense_voice")]
    AliyunBailian,
    SiliconFlow,
    Groq,
    OpenAiCompat,
    GoogleGemini,
}

impl Default for SpeechEngineKind {
    fn default() -> Self {
        SpeechEngineKind::AliyunBailian
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomAlias {
    pub alias: String,
    pub target_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualApp {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub speech_engine: SpeechEngineKind,
    pub aliyun_api_key: String,
    pub aliyun_endpoint: String,
    pub siliconflow_api_key: String,
    pub siliconflow_model: String,
    pub groq_api_key: String,
    pub groq_model: String,
    pub openai_api_key: String,
    pub openai_base_url: String,
    pub openai_model: String,
    pub google_api_key: String,
    pub google_model: String,
    pub auto_launch_voice: bool,
    pub hide_after_launch: bool,
    pub enable_starfield: bool,
    pub double_click_desktop_toggle: bool,
    pub glass_opacity: f32,
    pub custom_aliases: Vec<CustomAlias>,
    pub custom_scan_dirs: Vec<String>,
    pub manual_apps: Vec<ManualApp>,
    pub launcher_hotkey: String,
    pub voice_hotkey_mode: String,
    pub pinned_app_ids: Vec<String>,
    pub hidden_app_ids: Vec<String>,
    pub category_overrides: HashMap<String, AppCategory>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            speech_engine: SpeechEngineKind::AliyunBailian,
            aliyun_api_key: String::new(),
            aliyun_endpoint: "wss://dashscope.aliyuncs.com/api-ws/v1/inference".to_string(),
            siliconflow_api_key: String::new(),
            siliconflow_model: "FunAudioLLM/SenseVoiceSmall".to_string(),
            groq_api_key: String::new(),
            groq_model: "whisper-large-v3-turbo".to_string(),
            openai_api_key: String::new(),
            openai_base_url: "https://api.openai.com/v1".to_string(),
            openai_model: "whisper-1".to_string(),
            google_api_key: String::new(),
            google_model: "gemini-2.5-flash".to_string(),
            auto_launch_voice: true,
            hide_after_launch: true,
            enable_starfield: true,
            double_click_desktop_toggle: true,
            glass_opacity: 0.90,
            custom_aliases: Vec::new(),
            custom_scan_dirs: Vec::new(),
            manual_apps: Vec::new(),
            launcher_hotkey: "Alt+Space".to_string(),
            voice_hotkey_mode: "alt_v".to_string(),
            pinned_app_ids: Vec::new(),
            hidden_app_ids: Vec::new(),
            category_overrides: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceRecognizeResult {
    pub raw_text: String,
    pub cleaned_query: String,
    pub matched_app: Option<AppEntry>,
    pub launched: bool,
    pub message: String,
    pub engine_used: String,
    pub ambiguous: bool,
    pub candidates: Vec<AppEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DropAddResult {
    pub added_apps: Vec<String>,
    pub added_dirs: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoicePillState {
    /// "idle" | "listening" | "processing" | "success" | "error"
    pub phase: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchResult {
    pub ok: bool,
    pub message: String,
    pub desktop_icons_visible: Option<bool>,
    pub trigger_rescan: bool,
}

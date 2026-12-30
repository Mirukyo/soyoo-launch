export type AppCategory =
  | 'social'
  | 'media'
  | 'game'
  | 'office'
  | 'tool'
  | 'system'
  | 'action';

export interface AppEntry {
  id: string;
  name: string;
  subtitle: string;
  category: AppCategory;
  launch_kind: string;
  target: string;
  icon_data_url: string | null;
  has_icon: boolean;
  aliases: string[];
  pinyin_full: string;
  pinyin_initials: string;
  use_count: number;
  last_used: number;
}

export type SpeechEngineKind =
  | 'aliyun_bailian'
  | 'silicon_flow'
  | 'groq'
  | 'open_ai_compat'
  | 'google_gemini';

export interface CustomAlias {
  alias: string;
  target_name: string;
}

export interface ManualApp {
  name: string;
  path: string;
}

export interface AppSettings {
  speech_engine: SpeechEngineKind;
  aliyun_api_key: string;
  aliyun_endpoint: string;
  siliconflow_api_key: string;
  siliconflow_model: string;
  groq_api_key: string;
  groq_model: string;
  openai_api_key: string;
  openai_base_url: string;
  openai_model: string;
  google_api_key: string;
  google_model: string;
  auto_launch_voice: boolean;
  hide_after_launch: boolean;
  enable_starfield: boolean;
  double_click_desktop_toggle: boolean;
  glass_opacity: number;
  custom_aliases: CustomAlias[];
  custom_scan_dirs: string[];
  manual_apps: ManualApp[];
  launcher_hotkey: string;
  voice_hotkey_mode: 'alt_v' | 'right_alt' | 'off';
  pinned_app_ids: string[];
  hidden_app_ids: string[];
  category_overrides: Record<string, AppCategory>;
}

export interface VoiceRecognizeResult {
  raw_text: string;
  cleaned_query: string;
  matched_app: AppEntry | null;
  launched: boolean;
  message: string;
  engine_used: string;
  ambiguous: boolean;
  candidates: AppEntry[];
}

export interface DropAddResult {
  added_apps: string[];
  added_dirs: string[];
  message: string;
}

export interface VoicePillState {
  phase: 'idle' | 'listening' | 'processing' | 'success' | 'error' | 'hiding';
  text: string;
}

export interface LaunchResult {
  ok: boolean;
  message: string;
  desktop_icons_visible: boolean | null;
  trigger_rescan: boolean;
}

export type CategoryFilter =
  | 'all'
  | 'social'
  | 'media'
  | 'game'
  | 'office'
  | 'tool'
  | 'system'
  | 'action';

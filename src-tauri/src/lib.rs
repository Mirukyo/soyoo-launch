mod index;
mod models;
mod nlu;
mod platform;
mod speech;

use crate::index::matcher::{build_aliases, search_entries, search_entries_scored};
use crate::index::store::{load_state, save_state, PersistedState, UsageRecord};
use crate::models::{
    AppCategory, AppEntry, AppSettings, CustomAlias, DropAddResult, LaunchResult, ManualApp,
    SpeechEngineKind, VoicePillState, VoiceRecognizeResult,
};
use crate::nlu::intent::{clean_voice_command, strip_asr_tags, CleanedIntent};
use crate::platform::{desktop, hotkey, launcher, scanner};
use crate::speech::{aliyun_bailian, audio::AudioRecorder, google_provider, openai_compat};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

struct AppState {
    apps: Arc<Mutex<Vec<AppEntry>>>,
    icons: Arc<Mutex<HashMap<String, String>>>,
    persisted: Arc<Mutex<PersistedState>>,
    recorder: Arc<AudioRecorder>,
    scan_ready: Arc<AtomicBool>,
    hotkey_warning: Arc<Mutex<Option<String>>>,
    active_launcher_hotkey: Arc<Mutex<Option<Shortcut>>>,
}

static WINDOW_HIDING_SINCE_MS: AtomicU64 = AtomicU64::new(0);
static PILL_GENERATION: AtomicU64 = AtomicU64::new(0);

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_window_hiding() -> bool {
    let since = WINDOW_HIDING_SINCE_MS.load(Ordering::SeqCst);
    since != 0 && now_millis().saturating_sub(since) < 600
}

pub(crate) fn parse_launcher_hotkey(spec: &str) -> Result<Shortcut, String> {
    let normalized = spec
        .trim()
        .to_lowercase()
        .replace(' ', "");
    match normalized.as_str() {
        "alt+space" => Ok(Shortcut::new(Some(Modifiers::ALT), Code::Space)),
        "ctrl+space" => Ok(Shortcut::new(Some(Modifiers::CONTROL), Code::Space)),
        "alt+q" => Ok(Shortcut::new(Some(Modifiers::ALT), Code::KeyQ)),
        "ctrl+alt+space" => Ok(Shortcut::new(
            Some(Modifiers::CONTROL | Modifiers::ALT),
            Code::Space,
        )),
        "alt+z" => Ok(Shortcut::new(Some(Modifiers::ALT), Code::KeyZ)),
        _ => Err(format!("暂不支持的快捷键「{spec}」，请从预设中选择")),
    }
}

fn apply_launcher_hotkey(app: &AppHandle, state: &AppState, spec: &str) -> Result<(), String> {
    let new_shortcut = parse_launcher_hotkey(spec)?;
    let old_shortcut = state
        .active_launcher_hotkey
        .lock()
        .map(|g| *g)
        .unwrap_or(None);

    if old_shortcut == Some(new_shortcut) {
        return Ok(());
    }

    if let Some(old) = old_shortcut {
        let _ = app.global_shortcut().unregister(old);
    }

    if app.global_shortcut().register(new_shortcut).is_err() {
        // Best-effort rollback to previous working hotkey
        if let Some(old) = old_shortcut {
            let _ = app.global_shortcut().register(old);
        }
        return Err(format!(
            "快捷键「{spec}」可能已被其他软件占用，请在设置中换一个试试"
        ));
    }

    if let Ok(mut g) = state.active_launcher_hotkey.lock() {
        *g = Some(new_shortcut);
    }
    if let Ok(mut w) = state.hotkey_warning.lock() {
        *w = None;
    }
    Ok(())
}

fn apply_usage(apps: &mut [AppEntry], persisted: &PersistedState) {
    for app in apps.iter_mut() {
        if let Some(rec) = persisted.usage.get(&app.id) {
            app.use_count = rec.count;
            app.last_used = rec.last_used;
        }
    }
}

fn record_app_usage(
    id: &str,
    persisted: &Arc<Mutex<PersistedState>>,
    apps: &Arc<Mutex<Vec<AppEntry>>>,
) {
    if let Ok(mut p) = persisted.lock() {
        let rec = p.usage.entry(id.to_string()).or_insert(UsageRecord {
            count: 0,
            last_used: 0,
        });
        rec.count = rec.count.saturating_add(1);
        rec.last_used = now_unix();
        save_state(&p);
        if let Ok(mut list) = apps.lock() {
            apply_usage(&mut list, &p);
        }
    }
}

fn position_and_show_voice_pill(app: &AppHandle) {
    if let Some(pill) = app.get_webview_window("voice-pill") {
        if let Ok(Some(monitor)) = pill.primary_monitor() {
            let mon_pos = monitor.position();
            let mon_size = monitor.size();
            let scale = monitor.scale_factor();
            let pill_w = (236.0 * scale) as i32;
            let pill_h = (58.0 * scale) as i32;
            let margin_bottom = (72.0 * scale) as i32;
            let x = mon_pos.x + (mon_size.width as i32 - pill_w) / 2;
            let y = mon_pos.y + mon_size.height as i32 - pill_h - margin_bottom;
            let _ = pill.set_position(PhysicalPosition::new(x, y));
        }
        let _ = pill.show();
    }
}

fn hide_voice_pill(app: &AppHandle) {
    if let Some(pill) = app.get_webview_window("voice-pill") {
        let _ = pill.hide();
    }
}

fn emit_pill_state(app: &AppHandle, phase: &str, text: &str) {
    let _ = app.emit_to(
        "voice-pill",
        "voice-pill-state",
        VoicePillState {
            phase: phase.to_string(),
            text: text.to_string(),
        },
    );
}

fn schedule_pill_hide(app: AppHandle, gen: u64, delay_ms: u64, text: String) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        if PILL_GENERATION.load(Ordering::SeqCst) != gen {
            return;
        }
        emit_pill_state(&app, "hiding", &text);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        if PILL_GENERATION.load(Ordering::SeqCst) != gen {
            return;
        }
        hide_voice_pill(&app);
    });
}

fn show_and_focus(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        WINDOW_HIDING_SINCE_MS.store(0, Ordering::SeqCst);
        let _ = win.show();
        let _ = win.set_focus();
        let _ = app.emit_to("main", "launcher-opened", ());
    }
}

fn toggle_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let visible = win.is_visible().unwrap_or(false);
        let focused = win.is_focused().unwrap_or(false);
        if visible && focused && !is_window_hiding() {
            WINDOW_HIDING_SINCE_MS.store(now_millis(), Ordering::SeqCst);
            let _ = app.emit_to("main", "launcher-request-hide", ());
        } else {
            show_and_focus(app);
        }
    }
}

fn filter_hidden(apps: &[AppEntry], hidden: &[String]) -> Vec<AppEntry> {
    if hidden.is_empty() {
        return apps.to_vec();
    }
    apps.iter()
        .filter(|a| !hidden.iter().any(|h| h == &a.id))
        .cloned()
        .collect()
}

fn append_missing_pinned(
    mut list: Vec<AppEntry>,
    all_visible: &[AppEntry],
    pinned_ids: &[String],
) -> Vec<AppEntry> {
    for pid in pinned_ids {
        if !list.iter().any(|a| &a.id == pid) {
            if let Some(found) = all_visible.iter().find(|a| &a.id == pid) {
                list.push(found.clone());
            }
        }
    }
    list
}

fn perform_scan_sync(
    apps: &Arc<Mutex<Vec<AppEntry>>>,
    icons: &Arc<Mutex<HashMap<String, String>>>,
    persisted: &Arc<Mutex<PersistedState>>,
    scan_ready: &Arc<AtomicBool>,
) -> Vec<AppEntry> {
    let (custom_aliases, custom_scan_dirs, manual_apps, hidden_ids, pinned_ids, cat_overrides) =
        persisted
            .lock()
            .map(|p| {
                (
                    p.settings.custom_aliases.clone(),
                    p.settings.custom_scan_dirs.clone(),
                    p.settings.manual_apps.clone(),
                    p.settings.hidden_app_ids.clone(),
                    p.settings.pinned_app_ids.clone(),
                    p.settings.category_overrides.clone(),
                )
            })
            .unwrap_or_default();

    let (mut fresh, fresh_icons) =
        scanner::scan_all_apps(&custom_aliases, &custom_scan_dirs, &manual_apps, &cat_overrides);
    if let Ok(p) = persisted.lock() {
        apply_usage(&mut fresh, &p);
    }
    if let Ok(mut g) = apps.lock() {
        *g = fresh.clone();
    }
    if let Ok(mut ic) = icons.lock() {
        *ic = fresh_icons;
    }
    scan_ready.store(true, Ordering::Release);
    let visible = filter_hidden(&fresh, &hidden_ids);
    append_missing_pinned(search_entries(&visible, "", None, 200), &visible, &pinned_ids)
}

fn rebuild_aliases_in_memory(
    apps: &Arc<Mutex<Vec<AppEntry>>>,
    persisted: &Arc<Mutex<PersistedState>>,
    removed_aliases: &[CustomAlias],
) -> Vec<AppEntry> {
    let (custom_aliases, hidden_ids, pinned_ids) = persisted
        .lock()
        .map(|p| {
            (
                p.settings.custom_aliases.clone(),
                p.settings.hidden_app_ids.clone(),
                p.settings.pinned_app_ids.clone(),
            )
        })
        .unwrap_or_default();

    let visible = if let Ok(mut list) = apps.lock() {
        for entry in list.iter_mut() {
            let entry_lower = entry.name.to_lowercase();
            let kept: Vec<String> = entry
                .aliases
                .iter()
                .filter(|al| {
                    !removed_aliases.iter().any(|ra| {
                        let tgt = ra.target_name.trim().to_lowercase();
                        ra.alias.eq_ignore_ascii_case(al)
                            && !tgt.is_empty()
                            && (entry_lower == tgt
                                || entry_lower.contains(&tgt)
                                || tgt.contains(&entry_lower))
                    })
                })
                .cloned()
                .collect();
            let kept_refs: Vec<&str> = kept.iter().map(|s| s.as_str()).collect();
            entry.aliases = build_aliases(&entry.name, &kept_refs, &custom_aliases);
        }
        filter_hidden(&list, &hidden_ids)
    } else {
        Vec::new()
    };
    append_missing_pinned(search_entries(&visible, "", None, 200), &visible, &pinned_ids)
}

fn find_app_by_id(apps: &Arc<Mutex<Vec<AppEntry>>>, id: &str) -> Result<AppEntry, String> {
    let guard = apps.lock().map_err(|_| "应用列表繁忙".to_string())?;
    guard
        .iter()
        .find(|a| a.id == id)
        .cloned()
        .ok_or_else(|| "找不到该应用，请点击刷新再试".to_string())
}

#[tauri::command]
fn get_apps(state: State<AppState>) -> Vec<AppEntry> {
    let apps = state.apps.lock().map(|g| g.clone()).unwrap_or_default();
    let (hidden, pinned) = state
        .persisted
        .lock()
        .map(|p| {
            (
                p.settings.hidden_app_ids.clone(),
                p.settings.pinned_app_ids.clone(),
            )
        })
        .unwrap_or_default();
    let visible = filter_hidden(&apps, &hidden);
    append_missing_pinned(search_entries(&visible, "", None, 200), &visible, &pinned)
}

#[tauri::command]
fn get_app_icons(state: State<AppState>) -> HashMap<String, String> {
    state.icons.lock().map(|g| g.clone()).unwrap_or_default()
}

#[tauri::command]
fn get_hotkey_warning(state: State<AppState>) -> Option<String> {
    state.hotkey_warning.lock().ok().and_then(|g| g.clone())
}

#[tauri::command]
fn is_scan_ready(state: State<AppState>) -> bool {
    state.scan_ready.load(Ordering::Acquire)
}

#[tauri::command]
fn search_apps(query: String, category: Option<String>, state: State<AppState>) -> Vec<AppEntry> {
    let apps = state.apps.lock().map(|g| g.clone()).unwrap_or_default();
    let (hidden, pinned) = state
        .persisted
        .lock()
        .map(|p| {
            (
                p.settings.hidden_app_ids.clone(),
                p.settings.pinned_app_ids.clone(),
            )
        })
        .unwrap_or_default();
    let visible = filter_hidden(&apps, &hidden);
    let found = search_entries(&visible, &query, category.as_deref(), 200);
    if query.trim().is_empty() && category.is_none() {
        append_missing_pinned(found, &visible, &pinned)
    } else {
        found
    }
}

#[tauri::command]
async fn rescan_apps(state: State<'_, AppState>) -> Result<Vec<AppEntry>, String> {
    let apps = state.apps.clone();
    let icons = state.icons.clone();
    let persisted = state.persisted.clone();
    let scan_ready = state.scan_ready.clone();
    tokio::task::spawn_blocking(move || perform_scan_sync(&apps, &icons, &persisted, &scan_ready))
        .await
        .map_err(|e| format!("扫描软件失败：{e}"))
}

fn launch_entry_and_record(
    entry: &AppEntry,
    persisted: &Arc<Mutex<PersistedState>>,
    apps: &Arc<Mutex<Vec<AppEntry>>>,
) -> Result<LaunchResult, String> {
    let result = launcher::launch_entry(entry)?;
    if entry.target != "action:rescan_apps" {
        record_app_usage(&entry.id, persisted, apps);
    }
    Ok(result)
}

#[tauri::command]
async fn launch_app(id: String, state: State<'_, AppState>) -> Result<LaunchResult, String> {
    let entry = find_app_by_id(&state.apps, &id)?;
    let persisted = state.persisted.clone();
    let apps = state.apps.clone();
    tokio::task::spawn_blocking(move || launch_entry_and_record(&entry, &persisted, &apps))
        .await
        .map_err(|e| format!("启动失败：{e}"))?
}

#[tauri::command]
async fn open_app_location(id: String, state: State<'_, AppState>) -> Result<String, String> {
    let entry = find_app_by_id(&state.apps, &id)?;
    tokio::task::spawn_blocking(move || launcher::open_file_location(&entry))
        .await
        .map_err(|e| format!("打开文件夹失败：{e}"))?
}

#[tauri::command]
async fn launch_app_admin(id: String, state: State<'_, AppState>) -> Result<LaunchResult, String> {
    let entry = find_app_by_id(&state.apps, &id)?;
    let persisted = state.persisted.clone();
    let apps = state.apps.clone();
    tokio::task::spawn_blocking(move || {
        let res = launcher::launch_as_admin(&entry)?;
        record_app_usage(&entry.id, &persisted, &apps);
        Ok(res)
    })
    .await
    .map_err(|e| format!("管理员启动失败：{e}"))?
}

#[tauri::command]
async fn get_app_real_path(id: String, state: State<'_, AppState>) -> Result<String, String> {
    let entry = find_app_by_id(&state.apps, &id)?;
    tokio::task::spawn_blocking(move || launcher::get_resolved_path(&entry))
        .await
        .map_err(|e| format!("解析路径失败：{e}"))?
}

#[tauri::command]
fn toggle_pin_app(id: String, state: State<AppState>) -> Result<AppSettings, String> {
    let mut p = state
        .persisted
        .lock()
        .map_err(|_| "保存置顶状态失败".to_string())?;
    if let Some(pos) = p.settings.pinned_app_ids.iter().position(|x| x == &id) {
        p.settings.pinned_app_ids.remove(pos);
    } else {
        p.settings.pinned_app_ids.insert(0, id);
    }
    save_state(&p);
    Ok(p.settings.clone())
}

#[tauri::command]
fn move_pin_to_front(id: String, state: State<AppState>) -> Result<AppSettings, String> {
    let mut p = state
        .persisted
        .lock()
        .map_err(|_| "调整常用顺序失败".to_string())?;
    if let Some(pos) = p.settings.pinned_app_ids.iter().position(|x| x == &id) {
        p.settings.pinned_app_ids.remove(pos);
    }
    p.settings.pinned_app_ids.insert(0, id);
    save_state(&p);
    Ok(p.settings.clone())
}

#[tauri::command]
fn add_quick_alias(
    target_name: String,
    alias: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<AppSettings, String> {
    let a = alias.trim().to_string();
    let t = target_name.trim().to_string();
    if a.is_empty() || t.is_empty() {
        return Err("外号不能为空".to_string());
    }
    let updated_settings = {
        let mut p = state.persisted.lock().map_err(|_| "保存外号失败".to_string())?;
        if !p
            .settings
            .custom_aliases
            .iter()
            .any(|x| x.alias.eq_ignore_ascii_case(&a) && x.target_name.eq_ignore_ascii_case(&t))
        {
            p.settings.custom_aliases.push(CustomAlias {
                alias: a,
                target_name: t,
            });
            save_state(&p);
        }
        p.settings.clone()
    };
    let updated_apps = rebuild_aliases_in_memory(&state.apps, &state.persisted, &[]);
    let _ = app.emit_to("main", "apps-updated", updated_apps);
    Ok(updated_settings)
}

#[tauri::command]
async fn hide_or_remove_app(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(AppSettings, String), String> {
    let (target_name, target_path) = {
        let apps = state.apps.lock().map_err(|_| "应用列表繁忙".to_string())?;
        match apps.iter().find(|a| a.id == id) {
            Some(a) => (a.name.clone(), a.target.clone()),
            None => (String::new(), String::new()),
        }
    };

    let (updated_settings, msg, is_manual) = {
        let mut p = state.persisted.lock().map_err(|_| "操作失败".to_string())?;
        p.settings.pinned_app_ids.retain(|x| x != &id);
        if id.starts_with("manual:") {
            p.settings
                .manual_apps
                .retain(|m| !m.path.eq_ignore_ascii_case(&target_path));
            save_state(&p);
            (
                p.settings.clone(),
                format!("已移除手动收录的「{target_name}」"),
                true,
            )
        } else {
            if !p.settings.hidden_app_ids.iter().any(|x| x == &id) {
                p.settings.hidden_app_ids.push(id.clone());
                save_state(&p);
            }
            (
                p.settings.clone(),
                format!("已隐藏「{target_name}」（随时可在设置里恢复）"),
                false,
            )
        }
    };

    if is_manual {
        if let Ok(mut list) = state.apps.lock() {
            list.retain(|a| a.id != id);
        }
        if let Ok(mut ic) = state.icons.lock() {
            ic.remove(&id);
        }
    }

    let apps = state.apps.lock().map(|g| g.clone()).unwrap_or_default();
    let visible = filter_hidden(&apps, &updated_settings.hidden_app_ids);
    let _ = app.emit_to(
        "main",
        "apps-updated",
        append_missing_pinned(
            search_entries(&visible, "", None, 200),
            &visible,
            &updated_settings.pinned_app_ids,
        ),
    );

    Ok((updated_settings, msg))
}

#[tauri::command]
fn restore_hidden_apps(app: AppHandle, state: State<AppState>) -> Result<AppSettings, String> {
    let updated_settings = {
        let mut p = state.persisted.lock().map_err(|_| "恢复失败".to_string())?;
        p.settings.hidden_app_ids.clear();
        save_state(&p);
        p.settings.clone()
    };
    let apps = state.apps.lock().map(|g| g.clone()).unwrap_or_default();
    let _ = app.emit_to(
        "main",
        "apps-updated",
        append_missing_pinned(
            search_entries(&apps, "", None, 200),
            &apps,
            &updated_settings.pinned_app_ids,
        ),
    );
    Ok(updated_settings)
}

#[tauri::command]
fn set_app_category(
    id: String,
    category: AppCategory,
    app: AppHandle,
    state: State<AppState>,
) -> Result<AppSettings, String> {
    let (updated_settings, hidden_ids) = {
        let mut p = state.persisted.lock().map_err(|_| "保存分类失败".to_string())?;
        p.settings
            .category_overrides
            .insert(id.clone(), category.clone());
        save_state(&p);
        (p.settings.clone(), p.settings.hidden_app_ids.clone())
    };
    let updated_apps = {
        let mut apps = state.apps.lock().map_err(|_| "应用列表繁忙".to_string())?;
        for a in apps.iter_mut() {
            if a.id == id {
                a.category = category.clone();
            }
        }
        filter_hidden(&apps, &hidden_ids)
    };
    let _ = app.emit_to(
        "main",
        "apps-updated",
        append_missing_pinned(
            search_entries(&updated_apps, "", None, 200),
            &updated_apps,
            &updated_settings.pinned_app_ids,
        ),
    );
    Ok(updated_settings)
}

#[tauri::command]
async fn toggle_desktop_icons() -> Result<LaunchResult, String> {
    let visible = tokio::task::spawn_blocking(desktop::toggle_desktop_icons)
        .await
        .map_err(|e| format!("切换桌面图标失败：{e}"))??;
    Ok(LaunchResult {
        ok: true,
        message: if visible {
            "已恢复显示桌面图标".to_string()
        } else {
            "已隐藏桌面图标，桌面瞬间清爽！".to_string()
        },
        desktop_icons_visible: Some(visible),
        trigger_rescan: false,
    })
}

#[tauri::command]
fn get_desktop_icons_visible() -> bool {
    desktop::are_desktop_icons_visible()
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> AppSettings {
    state
        .persisted
        .lock()
        .map(|p| p.settings.clone())
        .unwrap_or_default()
}

#[tauri::command]
async fn save_settings(
    settings: AppSettings,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppSettings, String> {
    // Validate and apply launcher hotkey BEFORE persisting so conflicts fail cleanly
    apply_launcher_hotkey(&app, &state, &settings.launcher_hotkey)?;

    let (aliases_only_changed, dirs_or_manual_changed, old_aliases) = {
        let mut p = state
            .persisted
            .lock()
            .map_err(|_| "保存设置失败".to_string())?;
        let prev_aliases = p.settings.custom_aliases.clone();
        let aliases_changed = serde_json::to_string(&prev_aliases).ok()
            != serde_json::to_string(&settings.custom_aliases).ok();
        let dirs_changed = p.settings.custom_scan_dirs != settings.custom_scan_dirs;
        let manual_changed = serde_json::to_string(&p.settings.manual_apps).ok()
            != serde_json::to_string(&settings.manual_apps).ok();
        p.settings = settings.clone();
        hotkey::configure_hooks(
            &settings.voice_hotkey_mode,
            settings.double_click_desktop_toggle,
        );
        save_state(&p);
        (
            aliases_changed && !dirs_changed && !manual_changed,
            dirs_changed || manual_changed,
            prev_aliases,
        )
    };

    if aliases_only_changed {
        let removed: Vec<CustomAlias> = old_aliases
            .into_iter()
            .filter(|old| {
                !settings.custom_aliases.iter().any(|cur| {
                    cur.alias.eq_ignore_ascii_case(&old.alias)
                        && cur.target_name.eq_ignore_ascii_case(&old.target_name)
                })
            })
            .collect();
        let updated = rebuild_aliases_in_memory(&state.apps, &state.persisted, &removed);
        let _ = app.emit_to("main", "apps-updated", updated);
    } else if dirs_or_manual_changed {
        let apps = state.apps.clone();
        let icons = state.icons.clone();
        let persisted = state.persisted.clone();
        let scan_ready = state.scan_ready.clone();
        let updated = tokio::task::spawn_blocking(move || {
            perform_scan_sync(&apps, &icons, &persisted, &scan_ready)
        })
        .await
        .map_err(|e| format!("刷新软件列表失败：{e}"))?;
        let _ = app.emit_to("main", "apps-updated", updated);
    }

    Ok(settings)
}

#[tauri::command]
async fn add_dropped_paths(
    app: AppHandle,
    paths: Vec<String>,
    state: State<'_, AppState>,
) -> Result<DropAddResult, String> {
    let mut added_apps = Vec::new();
    let mut added_dirs = Vec::new();

    {
        let mut p = state
            .persisted
            .lock()
            .map_err(|_| "保存收录失败".to_string())?;

        for raw in paths {
            let trimmed = raw.trim().to_string();
            let path = Path::new(&trimmed);
            if !path.exists() {
                continue;
            }
            if path.is_dir() {
                let exists = p
                    .settings
                    .custom_scan_dirs
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&trimmed));
                if !exists {
                    p.settings.custom_scan_dirs.push(trimmed.clone());
                    let label = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&trimmed)
                        .to_string();
                    added_dirs.push(label);
                }
            } else if path.is_file() {
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default();
                if !matches!(ext.as_str(), "exe" | "lnk" | "url" | "bat" | "cmd") {
                    continue;
                }
                let exists = p
                    .settings
                    .manual_apps
                    .iter()
                    .any(|m| m.path.eq_ignore_ascii_case(&trimmed));
                if !exists {
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("未命名软件")
                        .trim()
                        .to_string();
                    p.settings.manual_apps.push(ManualApp {
                        name: name.clone(),
                        path: trimmed,
                    });
                    added_apps.push(name);
                }
            }
        }

        if !added_apps.is_empty() || !added_dirs.is_empty() {
            save_state(&p);
        }
    }

    if !added_apps.is_empty() || !added_dirs.is_empty() {
        let apps = state.apps.clone();
        let icons = state.icons.clone();
        let persisted = state.persisted.clone();
        let scan_ready = state.scan_ready.clone();
        let updated = tokio::task::spawn_blocking(move || {
            perform_scan_sync(&apps, &icons, &persisted, &scan_ready)
        })
        .await
        .map_err(|e| format!("收录后刷新失败：{e}"))?;
        let _ = app.emit_to("main", "apps-updated", updated);
    }

    let message = if !added_apps.is_empty() && !added_dirs.is_empty() {
        format!(
            "已收录 {} 个绿色软件和 {} 个软件文件夹，以后直接打字或说话就能开！",
            added_apps.len(),
            added_dirs.len()
        )
    } else if !added_apps.is_empty() {
        format!(
            "已收录「{}」，以后直接打字或说话就能打开！",
            added_apps.join("、")
        )
    } else if !added_dirs.is_empty() {
        format!(
            "已添加软件文件夹「{}」，里面的绿色软件已自动收录！",
            added_dirs.join("、")
        )
    } else {
        "没有新增内容（可能已经收录过，或拖入的不是软件/文件夹）".to_string()
    };

    Ok(DropAddResult {
        added_apps,
        added_dirs,
        message,
    })
}

#[tauri::command]
async fn pick_scan_folder() -> Result<Option<String>, String> {
    let picked = tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("选择存放绿色软件或游戏的文件夹")
            .pick_folder()
    })
    .await
    .map_err(|e| format!("打开文件夹选择框失败：{e}"))?;
    Ok(picked.map(|p| p.to_string_lossy().to_string()))
}

#[tauri::command]
async fn pick_manual_app() -> Result<Option<ManualApp>, String> {
    let picked = tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("选择要收录的绿色软件或快捷方式")
            .add_filter("程序与快捷方式", &["exe", "lnk", "url", "bat", "cmd"])
            .pick_file()
    })
    .await
    .map_err(|e| format!("打开文件选择框失败：{e}"))?;
    Ok(picked.map(|p| {
        let name = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("未命名软件")
            .trim()
            .to_string();
        ManualApp {
            name,
            path: p.to_string_lossy().to_string(),
        }
    }))
}

fn check_voice_ready(settings: &AppSettings) -> Result<(), String> {
    match settings.speech_engine {
        SpeechEngineKind::AliyunBailian if settings.aliyun_api_key.trim().is_empty() => {
            Err("NEED_API_KEY:阿里云百炼".to_string())
        }
        SpeechEngineKind::SiliconFlow if settings.siliconflow_api_key.trim().is_empty() => {
            Err("NEED_API_KEY:硅基流动".to_string())
        }
        SpeechEngineKind::Groq if settings.groq_api_key.trim().is_empty() => {
            Err("NEED_API_KEY:Groq".to_string())
        }
        SpeechEngineKind::OpenAiCompat if settings.openai_api_key.trim().is_empty() => {
            Err("NEED_API_KEY:OpenAI / 中转站".to_string())
        }
        SpeechEngineKind::GoogleGemini if settings.google_api_key.trim().is_empty() => {
            Err("NEED_API_KEY:Google Gemini".to_string())
        }
        _ => Ok(()),
    }
}

#[tauri::command]
fn start_voice_recording(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let settings = state
        .persisted
        .lock()
        .map(|p| p.settings.clone())
        .unwrap_or_default();
    check_voice_ready(&settings)?;

    let app_for_emit = app.clone();
    state.recorder.start(move |level| {
        let _ = app_for_emit.emit_to("main", "voice-level", level);
    })
}

#[tauri::command]
fn cancel_voice_recording(state: State<AppState>) {
    state.recorder.cancel();
}

async fn recognize_and_execute(
    app: &AppHandle,
    state: &AppState,
) -> Result<VoiceRecognizeResult, String> {
    let capture = state.recorder.stop()?;
    let settings = state
        .persisted
        .lock()
        .map(|p| p.settings.clone())
        .unwrap_or_default();

    let (engine_label, raw_text) = match settings.speech_engine {
        SpeechEngineKind::AliyunBailian => {
            let txt = aliyun_bailian::transcribe_pcm_16k(
                &capture.pcm_16k,
                &settings.aliyun_api_key,
                &settings.aliyun_endpoint,
            )
            .await?;
            ("阿里云百炼", txt)
        }
        SpeechEngineKind::SiliconFlow => {
            let txt = openai_compat::transcribe_wav(
                &capture.wav_bytes,
                &settings.siliconflow_api_key,
                "https://api.siliconflow.cn/v1",
                &settings.siliconflow_model,
                "硅基流动",
                false,
            )
            .await?;
            ("硅基流动", txt)
        }
        SpeechEngineKind::Groq => {
            let txt = openai_compat::transcribe_wav(
                &capture.wav_bytes,
                &settings.groq_api_key,
                "https://api.groq.com/openai/v1",
                &settings.groq_model,
                "Groq",
                true,
            )
            .await?;
            ("Groq", txt)
        }
        SpeechEngineKind::OpenAiCompat => {
            let txt = openai_compat::transcribe_wav(
                &capture.wav_bytes,
                &settings.openai_api_key,
                &settings.openai_base_url,
                &settings.openai_model,
                "OpenAI / 中转站",
                true,
            )
            .await?;
            ("OpenAI / 中转站", txt)
        }
        SpeechEngineKind::GoogleGemini => {
            let txt = google_provider::transcribe_wav(
                &capture.wav_bytes,
                &settings.google_api_key,
                &settings.google_model,
            )
            .await?;
            ("Google Gemini", txt)
        }
    };

    let display_raw = strip_asr_tags(&raw_text).trim().to_string();
    let cleaned = clean_voice_command(&raw_text);

    match cleaned {
        CleanedIntent::Empty => Ok(VoiceRecognizeResult {
            raw_text: display_raw,
            cleaned_query: String::new(),
            matched_app: None,
            launched: false,
            message: "没有听清你说的软件名，再试一次吧".to_string(),
            engine_used: engine_label.to_string(),
            ambiguous: false,
            candidates: Vec::new(),
        }),
        CleanedIntent::Action(action_id) => {
            let message = match action_id.as_str() {
                "action:hide_desktop_icons" => {
                    let vis = tokio::task::spawn_blocking(|| desktop::set_desktop_icons_visible(false))
                        .await
                        .map_err(|e| format!("操作失败：{e}"))??;
                    let _ = app.emit_to("main", "desktop-icons-changed", vis);
                    "已帮你隐藏桌面图标！".to_string()
                }
                "action:show_desktop_icons" => {
                    let vis = tokio::task::spawn_blocking(|| desktop::set_desktop_icons_visible(true))
                        .await
                        .map_err(|e| format!("操作失败：{e}"))??;
                    let _ = app.emit_to("main", "desktop-icons-changed", vis);
                    "已帮你恢复显示桌面图标！".to_string()
                }
                "action:toggle_desktop_icons" => {
                    let vis = tokio::task::spawn_blocking(desktop::toggle_desktop_icons)
                        .await
                        .map_err(|e| format!("操作失败：{e}"))??;
                    let _ = app.emit_to("main", "desktop-icons-changed", vis);
                    if vis {
                        "已恢复显示桌面图标".to_string()
                    } else {
                        "已隐藏桌面图标".to_string()
                    }
                }
                other => {
                    let entry_opt = state
                        .apps
                        .lock()
                        .ok()
                        .and_then(|g| g.iter().find(|a| a.target == other).cloned());
                    if let Some(entry) = entry_opt {
                        let persisted = state.persisted.clone();
                        let apps = state.apps.clone();
                        let lr = tokio::task::spawn_blocking(move || {
                            launch_entry_and_record(&entry, &persisted, &apps)
                        })
                        .await
                        .map_err(|e| format!("执行快捷指令失败：{e}"))??;
                        lr.message
                    } else {
                        "已执行快捷指令".to_string()
                    }
                }
            };
            Ok(VoiceRecognizeResult {
                raw_text: display_raw.clone(),
                cleaned_query: display_raw,
                matched_app: None,
                launched: true,
                message,
                engine_used: engine_label.to_string(),
                ambiguous: false,
                candidates: Vec::new(),
            })
        }
        CleanedIntent::AppQuery(query) => {
            let apps_snapshot = state.apps.lock().map(|g| g.clone()).unwrap_or_default();
            let scored = search_entries_scored(&apps_snapshot, &query, None, 5);
            if let Some((top_score, best)) = scored.first().cloned() {
                let is_ambiguous = if scored.len() >= 2 {
                    let (second_score, second) = &scored[1];
                    let same_name = best.name.eq_ignore_ascii_case(&second.name);
                    let close_score = (top_score - second_score) <= 160
                        && best.use_count < second.use_count.saturating_add(3);
                    same_name || close_score
                } else {
                    false
                };

                if is_ambiguous {
                    let candidates: Vec<AppEntry> =
                        scored.into_iter().take(4).map(|(_, a)| a).collect();
                    let count = candidates.len();
                    Ok(VoiceRecognizeResult {
                        raw_text: display_raw,
                        cleaned_query: query.clone(),
                        matched_app: Some(best),
                        launched: false,
                        message: format!(
                            "找到 {count} 个与「{query}」相似或重名的软件，按数字键 1–{count} 或直接点击打开"
                        ),
                        engine_used: engine_label.to_string(),
                        ambiguous: true,
                        candidates,
                    })
                } else if settings.auto_launch_voice {
                    let best_clone = best.clone();
                    let persisted = state.persisted.clone();
                    let apps = state.apps.clone();
                    let lr = tokio::task::spawn_blocking(move || {
                        launch_entry_and_record(&best_clone, &persisted, &apps)
                    })
                    .await
                    .map_err(|e| format!("启动失败：{e}"))??;
                    Ok(VoiceRecognizeResult {
                        raw_text: display_raw,
                        cleaned_query: query,
                        matched_app: Some(best),
                        launched: lr.ok,
                        message: lr.message,
                        engine_used: engine_label.to_string(),
                        ambiguous: false,
                        candidates: Vec::new(),
                    })
                } else {
                    Ok(VoiceRecognizeResult {
                        raw_text: display_raw,
                        cleaned_query: query,
                        matched_app: Some(best.clone()),
                        launched: false,
                        message: format!("已找到「{}」，按回车即可打开", best.name),
                        engine_used: engine_label.to_string(),
                        ambiguous: false,
                        candidates: Vec::new(),
                    })
                }
            } else {
                Ok(VoiceRecognizeResult {
                    raw_text: display_raw,
                    cleaned_query: query.clone(),
                    matched_app: None,
                    launched: false,
                    message: format!("听到「{query}」，但没找到对应软件。如果是绿色软件，直接拖进窗口就能收录！"),
                    engine_used: engine_label.to_string(),
                    ambiguous: false,
                    candidates: Vec::new(),
                })
            }
        }
    }
}

#[tauri::command]
async fn stop_voice_and_recognize(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<VoiceRecognizeResult, String> {
    recognize_and_execute(&app, &state).await
}

#[tauri::command]
fn hide_window(app: AppHandle) {
    WINDOW_HIDING_SINCE_MS.store(0, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

pub fn run() {
    let persisted = load_state();
    let app_state = AppState {
        apps: Arc::new(Mutex::new(Vec::new())),
        icons: Arc::new(Mutex::new(HashMap::new())),
        persisted: Arc::new(Mutex::new(persisted)),
        recorder: Arc::new(AudioRecorder::default()),
        scan_ready: Arc::new(AtomicBool::new(false)),
        hotkey_warning: Arc::new(Mutex::new(None)),
        active_launcher_hotkey: Arc::new(Mutex::new(None)),
    };

    tauri::Builder::default()
        .manage(app_state)
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let state = app.state::<AppState>();
                    let active = state
                        .active_launcher_hotkey
                        .lock()
                        .ok()
                        .and_then(|g| *g);
                    if active == Some(*shortcut) {
                        toggle_window(app);
                    }
                })
                .build(),
        )
        .setup(move |app| {
            let (initial_dbl, initial_hk_mode, initial_launcher_hk) = app
                .state::<AppState>()
                .persisted
                .lock()
                .map(|p| {
                    (
                        p.settings.double_click_desktop_toggle,
                        p.settings.voice_hotkey_mode.clone(),
                        p.settings.launcher_hotkey.clone(),
                    )
                })
                .unwrap_or((true, "alt_v".to_string(), "Alt+Space".to_string()));

            // Register configured launcher hotkey without swallowing conflicts
            {
                let state = app.state::<AppState>();
                if let Err(warn_msg) =
                    apply_launcher_hotkey(app.handle(), &state, &initial_launcher_hk)
                {
                    if let Ok(mut w) = state.hotkey_warning.lock() {
                        *w = Some(warn_msg);
                    }
                }
            }

            // Start zero-injection UI Automation desktop double-click worker
            let app_for_desktop = app.handle().clone();
            desktop::start_desktop_double_click_worker(move |visible| {
                let _ = app_for_desktop.emit_to("main", "desktop-icons-changed", visible);
            });

            // Start single unified Win32 hook thread (dynamically installs/uninstalls hooks as configured)
            let app_for_ptt = app.handle().clone();
            hotkey::start_unified_hooks(&initial_hk_mode, initial_dbl, move |evt| match evt {
                hotkey::PttEvent::Start => {
                    let gen = PILL_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
                    let state = app_for_ptt.state::<AppState>();
                    let settings = state
                        .persisted
                        .lock()
                        .map(|p| p.settings.clone())
                        .unwrap_or_default();
                    if let Err(err) = check_voice_ready(&settings) {
                        hide_voice_pill(&app_for_ptt);
                        show_and_focus(&app_for_ptt);
                        let _ = app_for_ptt.emit_to("main", "voice-need-setup", err);
                        return;
                    }
                    emit_pill_state(&app_for_ptt, "listening", "");
                    position_and_show_voice_pill(&app_for_ptt);
                    let app_lvl = app_for_ptt.clone();
                    if let Err(e) = state.recorder.start(move |level| {
                        let _ = app_lvl.emit_to("voice-pill", "voice-level", level);
                    }) {
                        emit_pill_state(&app_for_ptt, "error", &e);
                        schedule_pill_hide(app_for_ptt.clone(), gen, 1300, e);
                    }
                }
                hotkey::PttEvent::Stop => {
                    let state = app_for_ptt.state::<AppState>();
                    if !state.recorder.is_recording() {
                        return;
                    }
                    let gen = PILL_GENERATION.load(Ordering::SeqCst);
                    emit_pill_state(&app_for_ptt, "processing", "识别优化中");
                    let app_task = app_for_ptt.clone();
                    tauri::async_runtime::spawn(async move {
                        let state = app_task.state::<AppState>();
                        match recognize_and_execute(&app_task, &state).await {
                            Ok(res) if res.ambiguous => {
                                if PILL_GENERATION.load(Ordering::SeqCst) == gen {
                                    hide_voice_pill(&app_task);
                                }
                                show_and_focus(&app_task);
                                let _ = app_task.emit_to("main", "voice-ambiguous-result", res);
                            }
                            Ok(res) if res.launched => {
                                if PILL_GENERATION.load(Ordering::SeqCst) == gen {
                                    emit_pill_state(&app_task, "success", &res.message);
                                    schedule_pill_hide(app_task.clone(), gen, 900, res.message);
                                }
                            }
                            Ok(res) => {
                                if PILL_GENERATION.load(Ordering::SeqCst) == gen {
                                    emit_pill_state(&app_task, "error", &res.message);
                                    schedule_pill_hide(app_task.clone(), gen, 1400, res.message);
                                }
                            }
                            Err(msg) => {
                                if PILL_GENERATION.load(Ordering::SeqCst) == gen {
                                    emit_pill_state(&app_task, "error", &msg);
                                    schedule_pill_hide(app_task.clone(), gen, 1400, msg);
                                }
                            }
                        }
                    });
                }
            });

            // Scan installed apps quietly in the background so the splash window opens instantaneously
            let app_for_scan = app.handle().clone();
            std::thread::spawn(move || {
                let state = app_for_scan.state::<AppState>();
                let visible = perform_scan_sync(
                    &state.apps,
                    &state.icons,
                    &state.persisted,
                    &state.scan_ready,
                );
                let _ = app_for_scan.emit_to("main", "apps-ready", visible);
            });

            // System tray menu
            let open_item =
                MenuItem::with_id(app, "open", "打开 Soyoo Launch", true, None::<&str>)?;
            let voice_item =
                MenuItem::with_id(app, "voice", "语音打开软件", true, None::<&str>)?;
            let desktop_item = MenuItem::with_id(
                app,
                "toggle_desktop",
                "隐藏 / 显示桌面图标",
                true,
                None::<&str>,
            )?;
            let rescan_item = MenuItem::with_id(app, "rescan", "重新扫描软件", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;

            let menu = Menu::with_items(
                app,
                &[
                    &open_item,
                    &voice_item,
                    &desktop_item,
                    &rescan_item,
                    &quit_item,
                ],
            )?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("Soyoo Launch")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_and_focus(app),
                    "voice" => {
                        show_and_focus(app);
                        let _ = app.emit_to("main", "voice-hotkey-toggle", ());
                    }
                    "toggle_desktop" => {
                        let app_handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            if let Ok(Ok(vis)) =
                                tokio::task::spawn_blocking(desktop::toggle_desktop_icons).await
                            {
                                let _ = app_handle.emit_to("main", "desktop-icons-changed", vis);
                            }
                        });
                    }
                    "rescan" => {
                        let app_handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let state = app_handle.state::<AppState>();
                            let apps = state.apps.clone();
                            let icons = state.icons.clone();
                            let persisted = state.persisted.clone();
                            let scan_ready = state.scan_ready.clone();
                            if let Ok(updated) = tokio::task::spawn_blocking(move || {
                                perform_scan_sync(&apps, &icons, &persisted, &scan_ready)
                            })
                            .await
                            {
                                let _ = app_handle.emit_to("main", "apps-updated", updated);
                            }
                        });
                    }
                    "quit" => {
                        hotkey::shutdown_hooks();
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _ = tray_builder.build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                WINDOW_HIDING_SINCE_MS.store(now_millis(), Ordering::SeqCst);
                let _ = window.emit_to("main", "launcher-request-hide", ());
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_apps,
            get_app_icons,
            get_hotkey_warning,
            is_scan_ready,
            search_apps,
            launch_app,
            open_app_location,
            launch_app_admin,
            get_app_real_path,
            toggle_pin_app,
            move_pin_to_front,
            add_quick_alias,
            hide_or_remove_app,
            restore_hidden_apps,
            set_app_category,
            rescan_apps,
            toggle_desktop_icons,
            get_desktop_icons_visible,
            get_settings,
            save_settings,
            add_dropped_paths,
            pick_scan_folder,
            pick_manual_app,
            start_voice_recording,
            stop_voice_and_recognize,
            cancel_voice_recording,
            hide_window,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Soyoo Launch 时出现错误");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_launcher_hotkeys() {
        assert_eq!(
            parse_launcher_hotkey("Alt+Space").unwrap(),
            Shortcut::new(Some(Modifiers::ALT), Code::Space)
        );
        assert_eq!(
            parse_launcher_hotkey(" ctrl + space ").unwrap(),
            Shortcut::new(Some(Modifiers::CONTROL), Code::Space)
        );
        assert_eq!(
            parse_launcher_hotkey("Ctrl+Alt+Space").unwrap(),
            Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space)
        );
        assert!(parse_launcher_hotkey("Alt+Q").is_ok());
        assert!(parse_launcher_hotkey("Alt+Z").is_ok());
        assert!(parse_launcher_hotkey("Win+X").is_err());
    }

    #[test]
    #[ignore = "live Windows OS smoke test (run with --ignored --nocapture)"]
    fn native_windows_scan_and_lnk_resolve_smoke() {
        let t0 = std::time::Instant::now();
        let (apps, icons) =
            scanner::scan_all_apps(&[], &[], &[], &std::collections::HashMap::new());
        let elapsed_ms = t0.elapsed().as_millis();

        let uwp_count = apps.iter().filter(|a| a.launch_kind == "uwp").count();
        let lnk_apps: Vec<&AppEntry> = apps
            .iter()
            .filter(|a| a.launch_kind == "file" && a.target.to_lowercase().ends_with(".lnk"))
            .collect();
        let steam_count = apps.iter().filter(|a| a.id.starts_with("steam:")).count();

        println!(
            "SCAN_MS={elapsed_ms} TOTAL={} UWP={uwp_count} LNK={} STEAM={steam_count} ICONS={}",
            apps.len(),
            lnk_apps.len(),
            icons.len()
        );

        assert!(apps.len() > 20, "expected >20 apps, got {}", apps.len());
        assert!(uwp_count > 0, "expected native FOLDERID_AppsFolder UWP apps > 0");
        assert!(icons.len() > 5, "expected >5 extracted icons, got {}", icons.len());

        // Verify icon separation invariant
        for app in &apps {
            assert!(app.icon_data_url.is_none(), "AppEntry must not embed base64 icon");
            assert_eq!(
                app.has_icon,
                icons.contains_key(&app.id),
                "has_icon mismatch for {}",
                app.id
            );
        }

        // Verify unique IDs (no lnk: collisions)
        let unique_ids: std::collections::HashSet<&str> =
            apps.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(unique_ids.len(), apps.len(), "duplicate AppEntry IDs found");

        // Verify native COM IShellLinkW resolution speed & accuracy on up to 5 real .lnk files
        let mut resolved_ok = 0usize;
        for lnk in lnk_apps.iter().take(5) {
            let rt = std::time::Instant::now();
            let resolved = launcher::get_resolved_path(lnk).expect("resolve .lnk failed");
            let rms = rt.elapsed().as_millis();
            println!("LNK_RESOLVE {} -> {} ({rms}ms)", lnk.name, resolved);
            assert!(rms < 100, "native .lnk resolve too slow: {rms}ms");
            if !resolved.is_empty() && std::path::Path::new(&resolved).exists() {
                resolved_ok += 1;
            }
        }
        assert!(resolved_ok > 0, "expected at least one .lnk resolved via COM");

        let vis = desktop::are_desktop_icons_visible();
        println!("DESKTOP_ICONS_VISIBLE={vis}");
    }
}

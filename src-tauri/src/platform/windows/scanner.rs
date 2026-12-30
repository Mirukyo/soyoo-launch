use crate::index::matcher::{build_aliases, to_pinyin_pair};
use crate::models::{AppCategory, AppEntry, CustomAlias, ManualApp};
use crate::platform::windows::icons::{ComGuard, IconExtractor};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use windows::core::{w, Interface, GUID, PWSTR};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2,
    SHGetKnownFolderItem, KF_FLAG_DEFAULT, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
};

const PKEY_APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

fn short_hash(s: &str) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for b in s.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h
}

fn system32_dir() -> PathBuf {
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    windir.join("System32")
}

unsafe fn take_pwstr(pwstr: PWSTR) -> Option<String> {
    if pwstr.is_null() {
        return None;
    }
    let s = pwstr.to_string().ok();
    CoTaskMemFree(Some(pwstr.0 as *const _));
    s
}

fn should_skip_shortcut(name: &str) -> bool {
    let lower = name.to_lowercase();
    let skip_words = [
        "uninstall",
        "uninst",
        "卸载",
        "readme",
        "read me",
        "自述",
        "帮助文档",
        "使用说明",
        "手册",
        "manual",
        "website",
        "官方网站",
        "访问官网",
        "license",
        "changelog",
        "release notes",
        "update tool",
        "检查更新",
        "报告问题",
        "反馈",
        "documentation",
        "sdk prompt",
        "debuggable",
    ];
    if skip_words.iter().any(|w| lower.contains(w)) {
        return true;
    }
    lower == "help" || lower == "help.lnk" || lower == "官网" || lower == "文档"
}

pub fn classify_app(name: &str, target: &str, default_cat: AppCategory) -> AppCategory {
    if matches!(default_cat, AppCategory::System | AppCategory::Action) {
        return default_cat;
    }
    let hay = format!("{} {}", name.to_lowercase(), target.to_lowercase());

    let games = [
        "steam", "wegame", "epic games", "ubisoft", "ea app", "battle.net", "战网",
        "origin", "xbox", "riot", "mihoyo", "米哈游", "hypergryph", "鹰角", "明日方舟",
        "终末地", "endfield", "原神", "genshin", "崩坏", "星穹铁道", "绝区零", "鸣潮",
        "wuthering", "英雄联盟", "league of legends", "无畏契约", "valorant", "永劫无间",
        "黑神话", "minecraft", "我的世界", "roblox", "cs2", "dota", "apex", "pubg",
        "overwatch", "守望先锋", "雷电模拟器", "mumu", "夜神", "游戏", "game",
    ];
    if games.iter().any(|k| hay.contains(k)) {
        return AppCategory::Game;
    }

    let social = [
        "微信", "wechat", "weixin", "qq", "tim", "钉钉", "dingtalk", "飞书", "feishu",
        "lark", "企业微信", "discord", "telegram", "kook", "开黑啦", "yy语音", "skype",
        "zoom", "腾讯会议", "teams", "slack", "whatsapp", "line", "小红书", "微博", "豆瓣",
    ];
    if social.iter().any(|k| {
        if *k == "qq" {
            // Avoid misclassifying "qq音乐" as Social
            hay.contains("qq") && !hay.contains("music") && !hay.contains("音乐")
        } else {
            hay.contains(k)
        }
    }) {
        return AppCategory::Social;
    }

    let media = [
        "音乐", "music", "网易云", "cloudmusic", "qqmusic", "酷狗", "kugou", "酷我",
        "kuwo", "spotify", "itunes", "foobar", "bilibili", "哔哩哔哩", "抖音", "douyin",
        "快手", "爱奇艺", "腾讯视频", "优酷", "芒果tv", "potplayer", "vlc", "mpv",
        "剪映", "jianying", "capcut", "premiere", "after effects", "davinci", "obs",
        "bandicam", "虎牙", "斗鱼", "twitch", "audacity", "视频", "播放",
    ];
    if media.iter().any(|k| hay.contains(k)) {
        return AppCategory::Media;
    }

    let office = [
        "edge", "chrome", "firefox", "brave", "opera", "夸克", "浏览器", "browser",
        "word", "excel", "powerpoint", "outlook", "onenote", "wps", "office", "notion",
        "obsidian", "typora", "xmind", "pdf", "acrobat", "福昕", "foxit", "visual studio",
        "vscode", "pycharm", "intellij", "webstorm", "cursor", "antigravity", "sublime",
        "notepad", "记事本", "git", "github", "photoshop", "illustrator", "figma",
        "blender", "autocad", "cad", "画图", "paint", "有道", "翻译", "百度网盘",
        "阿里云盘", "迅雷", "onedrive", "dropbox", "文件资源管理器",
    ];
    if office.iter().any(|k| hay.contains(k)) {
        return AppCategory::Office;
    }

    default_cat
}

fn make_entry(
    id: String,
    name: String,
    subtitle: String,
    category: AppCategory,
    launch_kind: &str,
    target: String,
    icon_data_url: Option<String>,
    extra_aliases: &[&str],
    custom_aliases: &[CustomAlias],
) -> AppEntry {
    let aliases = build_aliases(&name, extra_aliases, custom_aliases);
    let (pinyin_full, pinyin_initials) = to_pinyin_pair(&name);
    let final_category = classify_app(&name, &target, category);
    AppEntry {
        id,
        name,
        subtitle,
        category: final_category,
        launch_kind: launch_kind.to_string(),
        target,
        has_icon: icon_data_url.is_some(),
        icon_data_url,
        aliases,
        pinyin_full,
        pinyin_initials,
        use_count: 0,
        last_used: 0,
    }
}

fn scan_shortcuts(extractor: &IconExtractor, custom_aliases: &[CustomAlias]) -> Vec<AppEntry> {
    let mut dirs_to_scan: Vec<(PathBuf, &str)> = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs_to_scan.push((
            PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs"),
            "开始菜单",
        ));
    }
    if let Some(programdata) = std::env::var_os("ProgramData") {
        dirs_to_scan.push((
            PathBuf::from(programdata).join(r"Microsoft\Windows\Start Menu\Programs"),
            "系统软件",
        ));
    }
    if let Some(desktop) = dirs::desktop_dir() {
        dirs_to_scan.push((desktop, "桌面应用"));
    }
    dirs_to_scan.push((PathBuf::from(r"C:\Users\Public\Desktop"), "公共桌面"));

    let mut entries = Vec::new();
    let mut seen_paths = HashSet::new();
    let mut seen_ids = HashSet::new();

    for (root, source_label) in dirs_to_scan {
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(&root)
            .max_depth(4)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            if ext != "lnk" && ext != "url" {
                continue;
            }
            let path_str = path.to_string_lossy().to_string();
            let path_lower = path_str.to_lowercase();
            if !seen_paths.insert(path_lower.clone()) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let clean_name = stem.trim().to_string();
            if clean_name.is_empty() || should_skip_shortcut(&clean_name) {
                continue;
            }

            let is_game_hint = {
                let l = clean_name.to_lowercase();
                l.contains("game") || l.contains("steam") || l.contains("epic") || l.contains("wegame")
            };
            let category = if ext == "url" && is_game_hint {
                AppCategory::Game
            } else {
                AppCategory::Tool
            };

            let icon = extractor.extract_icon_data_url(&path_str);
            let base_id = format!("lnk:{}", clean_name.to_lowercase());
            let id = if seen_ids.insert(base_id.clone()) {
                base_id
            } else {
                let disambig = format!("{base_id}:{:08x}", short_hash(&path_lower));
                seen_ids.insert(disambig.clone());
                disambig
            };
            entries.push(make_entry(
                id,
                clean_name,
                source_label.to_string(),
                category,
                "file",
                path_str,
                icon,
                &[],
                custom_aliases,
            ));
        }
    }

    entries
}

fn scan_uwp_apps(custom_aliases: &[CustomAlias]) -> Vec<AppEntry> {
    let _com = ComGuard::new();
    let mut entries = Vec::new();

    unsafe {
        let folder: IShellItem =
            match SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) {
                Ok(f) => f,
                Err(_) => return entries,
            };
        let enum_items: IEnumShellItems = match folder.BindToHandler(None, &BHID_EnumItems) {
            Ok(e) => e,
            Err(_) => return entries,
        };

        loop {
            let mut batch: [Option<IShellItem>; 1] = [None];
            let mut fetched = 0u32;
            if enum_items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = batch[0].take() else {
                break;
            };

            let name = item
                .GetDisplayName(SIGDN_NORMALDISPLAY)
                .ok()
                .and_then(|p| take_pwstr(p))
                .unwrap_or_default();
            let clean_name = name.trim().to_string();
            if clean_name.is_empty() || should_skip_shortcut(&clean_name) {
                continue;
            }

            let aumid_from_prop = item
                .cast::<IShellItem2>()
                .ok()
                .and_then(|i2| i2.GetString(&PKEY_APP_USER_MODEL_ID).ok())
                .and_then(|p| take_pwstr(p));

            let app_id = aumid_from_prop
                .or_else(|| {
                    item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)
                        .ok()
                        .and_then(|p| take_pwstr(p))
                        .map(|s| s.rsplit('\\').next().unwrap_or(&s).to_string())
                })
                .unwrap_or_default();
            let clean_id = app_id.trim().to_string();

            // Only pull true UWP / Store apps (contain '!') to avoid duplicating classic shortcuts
            if clean_id.is_empty() || !clean_id.contains('!') {
                continue;
            }

            entries.push(make_entry(
                format!("uwp:{}", clean_id.to_lowercase()),
                clean_name,
                "微软商店应用".to_string(),
                AppCategory::Tool,
                "uwp",
                clean_id,
                None,
                &[],
                custom_aliases,
            ));
        }
    }

    entries
}

fn parse_vdf_value(line: &str, key: &str) -> Option<String> {
    let key_token = format!("\"{key}\"");
    let trimmed = line.trim();
    if !trimmed.starts_with(&key_token) {
        return None;
    }
    let rest = trimmed[key_token.len()..].trim();
    let first_q = rest.find('"')?;
    let after = &rest[first_q + 1..];
    let second_q = after.find('"')?;
    Some(after[..second_q].to_string())
}

fn read_steam_path_from_registry() -> Option<PathBuf> {
    let mut buf = vec![0u16; 512];
    let mut byte_len = (buf.len() * std::mem::size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Valve\\Steam"),
            w!("SteamPath"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut byte_len),
        )
    };
    if status.is_err() {
        return None;
    }
    let u16_len = (byte_len as usize) / std::mem::size_of::<u16>();
    let end = buf[..u16_len.min(buf.len())]
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(u16_len.min(buf.len()));
    let s = String::from_utf16_lossy(&buf[..end]).trim().replace('/', "\\");
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

fn find_steam_roots() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(reg_path) = read_steam_path_from_registry() {
        candidates.push(reg_path);
    }

    for fallback in [
        r"C:\Program Files (x86)\Steam",
        r"D:\Steam",
        r"E:\Steam",
        r"F:\Steam",
        r"G:\Steam",
    ] {
        candidates.push(PathBuf::from(fallback));
    }

    let mut seen = HashSet::new();
    let mut libs = Vec::new();
    for root in candidates {
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if root.join("steamapps").exists() {
            let k = root.to_string_lossy().to_lowercase();
            if seen.insert(k) {
                libs.push(root.clone());
            }
        }
        if let Ok(content) = fs::read_to_string(&vdf) {
            for line in content.lines() {
                if let Some(val) = parse_vdf_value(line, "path") {
                    let unescaped = val.replace("\\\\", "\\");
                    let p = PathBuf::from(&unescaped);
                    if p.join("steamapps").exists() {
                        let k = p.to_string_lossy().to_lowercase();
                        if seen.insert(k) {
                            libs.push(p);
                        }
                    }
                }
            }
        }
    }
    libs
}

fn scan_steam_games(custom_aliases: &[CustomAlias]) -> Vec<AppEntry> {
    let mut entries = Vec::new();
    let mut seen_ids = HashSet::new();

    for lib in find_steam_roots() {
        let steamapps = lib.join("steamapps");
        let Ok(read_dir) = fs::read_dir(&steamapps) else {
            continue;
        };
        for item in read_dir.filter_map(|e| e.ok()) {
            let path = item.path();
            let fname = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_lowercase();
            if !fname.starts_with("appmanifest_") || !fname.ends_with(".acf") {
                continue;
            }
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let mut appid = None;
            let mut name = None;
            for line in content.lines() {
                if appid.is_none() {
                    appid = parse_vdf_value(line, "appid");
                }
                if name.is_none() {
                    name = parse_vdf_value(line, "name");
                }
            }
            if let (Some(id), Some(game_name)) = (appid, name) {
                let lower = game_name.to_lowercase();
                if lower.contains("redistributable")
                    || lower.contains("proton")
                    || lower.contains("steam linux runtime")
                    || lower.contains("steamworks")
                {
                    continue;
                }
                if seen_ids.insert(id.clone()) {
                    entries.push(make_entry(
                        format!("steam:{id}"),
                        game_name,
                        "Steam 游戏".to_string(),
                        AppCategory::Game,
                        "uri",
                        format!("steam://rungameid/{id}"),
                        None,
                        &[],
                        custom_aliases,
                    ));
                }
            }
        }
    }

    entries
}

fn builtin_system_and_actions(
    extractor: &IconExtractor,
    custom_aliases: &[CustomAlias],
) -> Vec<AppEntry> {
    let sys32 = system32_dir();
    let taskmgr_path = sys32.join("Taskmgr.exe");
    let control_path = sys32.join("control.exe");
    let calc_path = sys32.join("calc.exe");
    let notepad_path = sys32.join("notepad.exe");

    let mut items = vec![
        // Quick actions
        make_entry(
            "action:toggle_desktop_icons".to_string(),
            "隐藏 / 显示桌面图标".to_string(),
            "一键让杂乱桌面瞬间干净或恢复".to_string(),
            AppCategory::Action,
            "action",
            "action:toggle_desktop_icons".to_string(),
            None,
            &[
                "隐藏桌面图标",
                "显示桌面图标",
                "清空桌面",
                "恢复桌面",
                "隐藏图标",
                "收起桌面",
                "桌面图标",
                "切换桌面",
                "hide desktop",
            ],
            custom_aliases,
        ),
        make_entry(
            "action:open_downloads".to_string(),
            "打开下载文件夹".to_string(),
            "快捷动作 · 浏览最近下载的文件".to_string(),
            AppCategory::Action,
            "action",
            "action:open_downloads".to_string(),
            None,
            &["下载", "下载目录", "downloads"],
            custom_aliases,
        ),
        make_entry(
            "action:lock_screen".to_string(),
            "锁定电脑屏幕".to_string(),
            "快捷动作 · 离开座位时一键锁屏".to_string(),
            AppCategory::Action,
            "action",
            "action:lock_screen".to_string(),
            None,
            &["锁屏", "锁定屏幕", "锁电脑", "lock"],
            custom_aliases,
        ),
        make_entry(
            "action:rescan_apps".to_string(),
            "刷新软件列表".to_string(),
            "快捷动作 · 重新扫描电脑新装的软件".to_string(),
            AppCategory::Action,
            "action",
            "action:rescan_apps".to_string(),
            None,
            &["重新扫描", "刷新应用", "更新软件列表", "扫描软件"],
            custom_aliases,
        ),
        // Curated Windows system settings
        make_entry(
            "sys:bluetooth".to_string(),
            "蓝牙设置".to_string(),
            "系统设置 · 连接耳机、音箱与外设".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:bluetooth".to_string(),
            None,
            &["蓝牙", "耳机", "bluetooth"],
            custom_aliases,
        ),
        make_entry(
            "sys:wifi".to_string(),
            "Wi-Fi 与网络".to_string(),
            "系统设置 · 无线网络与连接状态".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:network-wifi".to_string(),
            None,
            &["网络", "wifi", "无线网", "上网"],
            custom_aliases,
        ),
        make_entry(
            "sys:display".to_string(),
            "显示与亮度".to_string(),
            "系统设置 · 分辨率、缩放与多屏".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:display".to_string(),
            None,
            &["屏幕", "亮度", "分辨率", "显示器", "display"],
            custom_aliases,
        ),
        make_entry(
            "sys:sound".to_string(),
            "声音设置".to_string(),
            "系统设置 · 音量、扬声器与麦克风".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:sound".to_string(),
            None,
            &["音量", "声音", "麦克风", "扬声器", "audio"],
            custom_aliases,
        ),
        make_entry(
            "sys:apps".to_string(),
            "应用卸载与管理".to_string(),
            "系统设置 · 查看或卸载已安装软件".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:appsfeatures".to_string(),
            None,
            &["卸载", "应用管理", "已安装应用", "软件管理"],
            custom_aliases,
        ),
        make_entry(
            "sys:storage".to_string(),
            "存储空间".to_string(),
            "系统设置 · 磁盘清理与空间占用".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:storagesense".to_string(),
            None,
            &["清理磁盘", "空间", "硬盘", "垃圾清理"],
            custom_aliases,
        ),
        make_entry(
            "sys:wallpaper".to_string(),
            "个性化壁纸".to_string(),
            "系统设置 · 更换桌面壁纸与主题".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:personalization-background".to_string(),
            None,
            &["壁纸", "换壁纸", "主题", "背景", "个性化"],
            custom_aliases,
        ),
        make_entry(
            "sys:power".to_string(),
            "电源与睡眠".to_string(),
            "系统设置 · 熄屏时间与电池模式".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:powersleep".to_string(),
            None,
            &["电源", "睡眠", "电池", "省电"],
            custom_aliases,
        ),
        make_entry(
            "sys:update".to_string(),
            "Windows 更新".to_string(),
            "系统设置 · 检查系统安全更新".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:windowsupdate".to_string(),
            None,
            &["系统更新", "更新", "windows update"],
            custom_aliases,
        ),
        make_entry(
            "sys:about".to_string(),
            "系统信息".to_string(),
            "系统设置 · 查看配置与系统版本".to_string(),
            AppCategory::System,
            "uri",
            "ms-settings:about".to_string(),
            None,
            &["关于电脑", "电脑配置", "系统版本", "about"],
            custom_aliases,
        ),
        make_entry(
            "sys:taskmgr".to_string(),
            "任务管理器".to_string(),
            "系统工具 · 查看进程与内存占用".to_string(),
            AppCategory::System,
            "file",
            "taskmgr.exe".to_string(),
            extract_icon_data_url_if_exists(extractor, &taskmgr_path),
            &["进程", "卡顿", "结束任务", "taskmgr"],
            custom_aliases,
        ),
        make_entry(
            "sys:control".to_string(),
            "控制面板".to_string(),
            "系统工具 · 经典 Windows 控制面板".to_string(),
            AppCategory::System,
            "file",
            "control.exe".to_string(),
            extract_icon_data_url_if_exists(extractor, &control_path),
            &["控制面板", "control panel"],
            custom_aliases,
        ),
        make_entry(
            "sys:screenclip".to_string(),
            "截屏工具".to_string(),
            "系统工具 · 快速区域截图".to_string(),
            AppCategory::System,
            "uri",
            "ms-screenclip:".to_string(),
            None,
            &["截图", "截屏", "screenshot"],
            custom_aliases,
        ),
    ];

    // Add classic calc/notepad fallback if not found in StartApps
    if calc_path.exists() {
        let s = calc_path.to_string_lossy().to_string();
        items.push(make_entry(
            "sys:calc".to_string(),
            "计算器".to_string(),
            "系统工具 · 日常计算与换算".to_string(),
            AppCategory::Tool,
            "file",
            s.clone(),
            extractor.extract_icon_data_url(&s),
            &["calculator", "calc", "算数"],
            custom_aliases,
        ));
    }

    if notepad_path.exists() {
        let s = notepad_path.to_string_lossy().to_string();
        items.push(make_entry(
            "sys:notepad".to_string(),
            "记事本".to_string(),
            "系统工具 · 快速记录文字".to_string(),
            AppCategory::Office,
            "file",
            s.clone(),
            extractor.extract_icon_data_url(&s),
            &["notepad", "文本编辑", "便签"],
            custom_aliases,
        ));
    }

    items
}

fn extract_icon_data_url_if_exists(extractor: &IconExtractor, path: &Path) -> Option<String> {
    if path.exists() {
        extractor.extract_icon_data_url(&path.to_string_lossy())
    } else {
        None
    }
}

fn short_parent_dir(path: &str) -> String {
    let p = Path::new(path);
    let Some(parent) = p.parent() else {
        return String::new();
    };
    let s = parent.to_string_lossy().to_string();
    if s.len() > 42 {
        let parts: Vec<&str> = s.split('\\').filter(|x| !x.is_empty()).collect();
        if parts.len() >= 3 {
            return format!("{}\\…\\{}\\{}", parts[0], parts[parts.len() - 2], parts[parts.len() - 1]);
        }
    }
    s
}

fn should_skip_portable_exe(name: &str) -> bool {
    let lower = name.to_lowercase();
    let skip_words = [
        "unins",
        "uninstall",
        "setup",
        "installer",
        "update",
        "updater",
        "crash",
        "helper",
        "redist",
        "dxsetup",
        "createdump",
        "elevate",
        "qtwebengineprocess",
        "notification_helper",
        "vcredist",
        "report",
    ];
    skip_words.iter().any(|w| lower.contains(w))
}

fn scan_custom_dirs(
    extractor: &IconExtractor,
    dirs: &[String],
    custom_aliases: &[CustomAlias],
) -> Vec<AppEntry> {
    let mut entries = Vec::new();
    let mut seen_paths = HashSet::new();

    for dir_str in dirs {
        let root = PathBuf::from(dir_str.trim());
        if !root.exists() || !root.is_dir() {
            continue;
        }
        for entry in WalkDir::new(&root)
            .max_depth(2)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            if ext != "exe" && ext != "lnk" && ext != "url" {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let clean_name = stem.trim().to_string();
            if clean_name.is_empty() || should_skip_shortcut(&clean_name) {
                continue;
            }
            if ext == "exe" && should_skip_portable_exe(&clean_name) {
                continue;
            }
            let path_str = path.to_string_lossy().to_string();
            let path_lower = path_str.to_lowercase();
            if !seen_paths.insert(path_lower.clone()) {
                continue;
            }
            let icon = extractor.extract_icon_data_url(&path_str);
            let parent_disp = short_parent_dir(&path_str);
            let subtitle = if parent_disp.is_empty() {
                "绿色软件".to_string()
            } else {
                format!("绿色软件 · {parent_disp}")
            };
            entries.push(make_entry(
                format!("custom:{path_lower}"),
                clean_name,
                subtitle,
                AppCategory::Tool,
                "file",
                path_str,
                icon,
                &[],
                custom_aliases,
            ));
        }
    }

    entries
}

fn scan_manual_apps(
    extractor: &IconExtractor,
    manual_apps: &[ManualApp],
    custom_aliases: &[CustomAlias],
) -> Vec<AppEntry> {
    let mut entries = Vec::new();
    let mut seen_paths = HashSet::new();

    for m in manual_apps {
        let trimmed_path = m.path.trim();
        if trimmed_path.is_empty() || !Path::new(trimmed_path).exists() {
            continue;
        }
        let path_lower = trimmed_path.to_lowercase();
        if !seen_paths.insert(path_lower.clone()) {
            continue;
        }
        let name = if !m.name.trim().is_empty() {
            m.name.trim().to_string()
        } else {
            Path::new(trimmed_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("未命名软件")
                .to_string()
        };
        let icon = extractor.extract_icon_data_url(trimmed_path);
        let parent_disp = short_parent_dir(trimmed_path);
        let subtitle = if parent_disp.is_empty() {
            "手动收录".to_string()
        } else {
            format!("手动收录 · {parent_disp}")
        };
        entries.push(make_entry(
            format!("manual:{path_lower}"),
            name,
            subtitle,
            AppCategory::Tool,
            "file",
            trimmed_path.to_string(),
            icon,
            &[],
            custom_aliases,
        ));
    }

    entries
}

pub fn scan_all_apps(
    custom_aliases: &[CustomAlias],
    custom_scan_dirs: &[String],
    manual_apps: &[ManualApp],
    category_overrides: &HashMap<String, AppCategory>,
) -> (Vec<AppEntry>, HashMap<String, String>) {
    let extractor = IconExtractor::new();
    let mut by_target: HashMap<String, AppEntry> = HashMap::new();
    let mut std_by_name: HashMap<String, String> = HashMap::new();

    let score_entry_quality = |e: &AppEntry| -> u8 {
        (e.has_icon as u8) * 10
            + match e.category {
                AppCategory::Action => 6,
                AppCategory::Game => 5,
                AppCategory::Social => 4,
                AppCategory::Media => 4,
                AppCategory::Office => 3,
                AppCategory::System => 3,
                AppCategory::Tool => 2,
            }
    };

    // Standard sources: deduplicate exact targets AND collapse StartMenu/UWP same-name duplicates
    let mut insert_standard = |entry: AppEntry| {
        let tgt_key = entry.target.to_lowercase();
        if by_target.contains_key(&tgt_key) {
            return;
        }
        let name_key = entry.name.to_lowercase();
        if let Some(existing_tgt) = std_by_name.get(&name_key) {
            if let Some(existing) = by_target.get(existing_tgt) {
                if score_entry_quality(&entry) > score_entry_quality(existing) {
                    let old_tgt = existing_tgt.clone();
                    by_target.remove(&old_tgt);
                    std_by_name.insert(name_key, tgt_key.clone());
                    by_target.insert(tgt_key, entry);
                }
                return;
            }
        }
        std_by_name.insert(name_key, tgt_key.clone());
        by_target.insert(tgt_key, entry);
    };

    for entry in builtin_system_and_actions(&extractor, custom_aliases) {
        insert_standard(entry);
    }
    for entry in scan_shortcuts(&extractor, custom_aliases) {
        insert_standard(entry);
    }
    for entry in scan_steam_games(custom_aliases) {
        insert_standard(entry);
    }
    for entry in scan_uwp_apps(custom_aliases) {
        insert_standard(entry);
    }

    // Portable/custom directories and manually dropped apps:
    // NEVER drop them due to sharing a name with another app! Only deduplicate identical target paths.
    for entry in scan_custom_dirs(&extractor, custom_scan_dirs, custom_aliases) {
        let tgt_key = entry.target.to_lowercase();
        by_target.entry(tgt_key).or_insert(entry);
    }
    for entry in scan_manual_apps(&extractor, manual_apps, custom_aliases) {
        let tgt_key = entry.target.to_lowercase();
        // Manual entry overrides auto-discovered entry pointing to the exact same path so user's name wins
        by_target.insert(tgt_key, entry);
    }

    let mut list: Vec<AppEntry> = by_target.into_values().collect();
    let mut icons: HashMap<String, String> = HashMap::new();

    // Enrich subtitle with folder path whenever 2+ entries share the same name
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for e in &list {
        *name_counts.entry(e.name.to_lowercase()).or_insert(0) += 1;
    }
    for e in &mut list {
        if name_counts.get(&e.name.to_lowercase()).copied().unwrap_or(0) >= 2
            && (e.launch_kind == "file")
            && !e.subtitle.contains('\\')
        {
            let dir = short_parent_dir(&e.target);
            if !dir.is_empty() {
                e.subtitle = format!("{} · {dir}", e.subtitle);
            }
        }
        // Apply any user-chosen category overrides
        if let Some(ov) = category_overrides.get(&e.id) {
            e.category = ov.clone();
        }
        // Move base64 icon strings into the side map so search IPC payloads stay tiny
        if let Some(url) = e.icon_data_url.take() {
            e.has_icon = true;
            icons.insert(e.id.clone(), url);
        }
    }

    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    (list, icons)
}

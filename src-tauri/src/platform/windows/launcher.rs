use crate::models::{AppEntry, LaunchResult};
use crate::platform::windows::desktop;
use crate::platform::windows::icons::ComGuard;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::core::{Interface, PCWSTR};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Shell::{
    ILCreateFromPathW, ILFree, IShellLinkW, SHOpenFolderAndSelectItems, ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn shell_open_with_verb(verb_str: &str, target: &str, params: Option<&str>) -> Result<(), String> {
    let verb = to_wide(verb_str);
    let file = to_wide(target);
    let params_wide = params.map(to_wide);
    let params_ptr = params_wide
        .as_ref()
        .map(|v| PCWSTR(v.as_ptr()))
        .unwrap_or(PCWSTR::null());

    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            params_ptr,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    if (res.0 as isize) <= 32 {
        Err(format!("未能打开「{}」，可能已被移动或卸载", target))
    } else {
        Ok(())
    }
}

fn shell_open(target: &str, params: Option<&str>) -> Result<(), String> {
    shell_open_with_verb("open", target, params)
}

fn resolve_shortcut_target(path: &str) -> String {
    if !path.to_lowercase().ends_with(".lnk") {
        return path.to_string();
    }

    let _com = ComGuard::new();
    let wide = to_wide(path);

    let resolved: Option<String> = unsafe {
        let link: IShellLinkW = match CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) {
            Ok(l) => l,
            Err(_) => return path.to_string(),
        };
        let persist: IPersistFile = match link.cast() {
            Ok(p) => p,
            Err(_) => return path.to_string(),
        };
        if persist.Load(PCWSTR(wide.as_ptr()), STGM(0)).is_err() {
            return path.to_string();
        }
        let mut buf = [0u16; 1024];
        if link.GetPath(&mut buf, std::ptr::null_mut(), 0).is_err() {
            return path.to_string();
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if !s.is_empty() && Path::new(&s).exists() {
            Some(s)
        } else {
            None
        }
    };

    resolved.unwrap_or_else(|| path.to_string())
}

pub fn get_resolved_path(entry: &AppEntry) -> Result<String, String> {
    if entry.launch_kind != "file" {
        return Err("这个项目没有对应的本地文件路径".to_string());
    }
    Ok(resolve_shortcut_target(&entry.target))
}

pub fn open_file_location(entry: &AppEntry) -> Result<String, String> {
    let resolved = get_resolved_path(entry)?;
    if !Path::new(&resolved).exists() {
        return Err("找不到这个文件，可能已被移动或卸载".to_string());
    }

    let _com = ComGuard::new();
    let wide = to_wide(&resolved);
    unsafe {
        let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
        if pidl.is_null() {
            return Err("打开文件夹失败：无法定位目标路径".to_string());
        }
        let res = SHOpenFolderAndSelectItems(pidl, None, 0);
        ILFree(Some(pidl as *const _));
        res.map_err(|e| format!("打开文件夹失败：{e}"))?;
    }
    Ok(format!("已打开「{}」所在位置", entry.name))
}

pub fn launch_as_admin(entry: &AppEntry) -> Result<LaunchResult, String> {
    if entry.launch_kind != "file" {
        return Err("这个项目不支持以管理员身份运行".to_string());
    }
    let res = shell_open_with_verb("runas", &entry.target, None);
    if res.is_err() {
        let resolved = resolve_shortcut_target(&entry.target);
        shell_open_with_verb("runas", &resolved, None)?;
    }
    Ok(LaunchResult {
        ok: true,
        message: format!("已请求以管理员身份打开 {}", entry.name),
        desktop_icons_visible: None,
        trigger_rescan: false,
    })
}

pub fn launch_entry(entry: &AppEntry) -> Result<LaunchResult, String> {
    match entry.launch_kind.as_str() {
        "action" => match entry.target.as_str() {
            "action:toggle_desktop_icons" => {
                let visible = desktop::toggle_desktop_icons()?;
                let msg = if visible {
                    "已恢复显示桌面图标"
                } else {
                    "已隐藏桌面图标，桌面瞬间清爽！"
                };
                Ok(LaunchResult {
                    ok: true,
                    message: msg.to_string(),
                    desktop_icons_visible: Some(visible),
                    trigger_rescan: false,
                })
            }
            "action:hide_desktop_icons" => {
                let visible = desktop::set_desktop_icons_visible(false)?;
                Ok(LaunchResult {
                    ok: true,
                    message: "已隐藏桌面图标，桌面瞬间清爽！".to_string(),
                    desktop_icons_visible: Some(visible),
                    trigger_rescan: false,
                })
            }
            "action:show_desktop_icons" => {
                let visible = desktop::set_desktop_icons_visible(true)?;
                Ok(LaunchResult {
                    ok: true,
                    message: "已恢复显示桌面图标".to_string(),
                    desktop_icons_visible: Some(visible),
                    trigger_rescan: false,
                })
            }
            "action:open_downloads" => {
                let dir = dirs::download_dir()
                    .ok_or_else(|| "找不到系统下载文件夹".to_string())?;
                shell_open(&dir.to_string_lossy(), None)?;
                Ok(LaunchResult {
                    ok: true,
                    message: "已打开下载文件夹".to_string(),
                    desktop_icons_visible: None,
                    trigger_rescan: false,
                })
            }
            "action:lock_screen" => {
                unsafe {
                    LockWorkStation().map_err(|e| format!("锁屏失败：{e}"))?;
                }
                Ok(LaunchResult {
                    ok: true,
                    message: "已锁定电脑屏幕".to_string(),
                    desktop_icons_visible: None,
                    trigger_rescan: false,
                })
            }
            "action:rescan_apps" => Ok(LaunchResult {
                ok: true,
                message: "正在重新扫描电脑里的软件…".to_string(),
                desktop_icons_visible: None,
                trigger_rescan: true,
            }),
            other => Err(format!("未知快捷指令：{other}")),
        },
        "uwp" => {
            let arg = format!("shell:AppsFolder\\{}", entry.target);
            shell_open("explorer.exe", Some(&arg))?;
            Ok(LaunchResult {
                ok: true,
                message: format!("已打开 {}", entry.name),
                desktop_icons_visible: None,
                trigger_rescan: false,
            })
        }
        "uri" | "file" => {
            shell_open(&entry.target, None)?;
            Ok(LaunchResult {
                ok: true,
                message: format!("已打开 {}", entry.name),
                desktop_icons_visible: None,
                trigger_rescan: false,
            })
        }
        other => Err(format!("暂不支持的启动类型：{other}")),
    }
}

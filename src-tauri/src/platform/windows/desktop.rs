use crate::platform::windows::icons::ComGuard;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, UIA_ListControlTypeId, UIA_PaneControlTypeId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetDoubleClickTime, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EnumWindows, FindWindowExW, FindWindowW, GetParent, GetSystemMetrics,
    IsWindowVisible, SendMessageW, WindowFromPoint, MSLLHOOKSTRUCT, SM_CXDOUBLECLK,
    SM_CYDOUBLECLK, WM_COMMAND, WM_LBUTTONUP,
};

const TOGGLE_DESKTOP_ICONS_CMD: usize = 0x7402;

static DOUBLE_CLICK_ENABLED: AtomicBool = AtomicBool::new(true);
static CLICK_TX: OnceLock<mpsc::Sender<(i32, i32)>> = OnceLock::new();

pub fn set_double_click_enabled(enabled: bool) {
    DOUBLE_CLICK_ENABLED.store(enabled, Ordering::Relaxed);
}

struct FindShellCtx {
    def_view: HWND,
}

unsafe extern "system" fn enum_worker_windows(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut FindShellCtx);
    let view = FindWindowExW(hwnd, HWND::default(), w!("SHELLDLL_DefView"), PCWSTR::null());
    if let Ok(view_hwnd) = view {
        if !view_hwnd.0.is_null() {
            ctx.def_view = view_hwnd;
            return BOOL(0);
        }
    }
    BOOL(1)
}

fn find_shell_def_view() -> Option<HWND> {
    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) {
            if !progman.0.is_null() {
                if let Ok(view) =
                    FindWindowExW(progman, HWND::default(), w!("SHELLDLL_DefView"), PCWSTR::null())
                {
                    if !view.0.is_null() {
                        return Some(view);
                    }
                }
            }
        }

        // On Windows 10/11 with Wallpaper Engine or slide-show backgrounds,
        // SHELLDLL_DefView moves under a WorkerW top-level window.
        let mut ctx = FindShellCtx {
            def_view: HWND::default(),
        };
        let _ = EnumWindows(
            Some(enum_worker_windows),
            LPARAM(&mut ctx as *mut FindShellCtx as isize),
        );
        if !ctx.def_view.0.is_null() {
            Some(ctx.def_view)
        } else {
            None
        }
    }
}

fn find_desktop_list_view(def_view: HWND) -> Option<HWND> {
    unsafe {
        if let Ok(list_view) =
            FindWindowExW(def_view, HWND::default(), w!("SysListView32"), PCWSTR::null())
        {
            if !list_view.0.is_null() {
                return Some(list_view);
            }
        }
    }
    None
}

pub fn are_desktop_icons_visible() -> bool {
    let Some(def_view) = find_shell_def_view() else {
        return true;
    };
    if let Some(list_view) = find_desktop_list_view(def_view) {
        unsafe {
            return IsWindowVisible(list_view).as_bool();
        }
    }
    true
}

pub fn toggle_desktop_icons() -> Result<bool, String> {
    let def_view = find_shell_def_view()
        .ok_or_else(|| "未能定位 Windows 桌面图标层，请稍后再试".to_string())?;
    let before = are_desktop_icons_visible();
    unsafe {
        SendMessageW(
            def_view,
            WM_COMMAND,
            WPARAM(TOGGLE_DESKTOP_ICONS_CMD),
            LPARAM(0),
        );
    }
    // Poll briefly until Explorer flips the ListView visibility instead of sleeping a fixed 90ms
    let deadline = Instant::now() + Duration::from_millis(120);
    loop {
        let now_vis = are_desktop_icons_visible();
        if now_vis != before || Instant::now() >= deadline {
            return Ok(now_vis);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn set_desktop_icons_visible(desired_visible: bool) -> Result<bool, String> {
    let current = are_desktop_icons_visible();
    if current == desired_visible {
        return Ok(current);
    }
    toggle_desktop_icons()
}

thread_local! {
    static LAST_CLICK: Cell<Option<(Instant, i32, i32)>> = const { Cell::new(None) };
}

pub(crate) unsafe extern "system" fn low_level_mouse_proc(
    n_code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if n_code >= 0
        && wparam.0 as u32 == WM_LBUTTONUP
        && DOUBLE_CLICK_ENABLED.load(Ordering::Relaxed)
    {
        let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let x = info.pt.x;
        let y = info.pt.y;
        let now = Instant::now();
        let max_ms = GetDoubleClickTime().clamp(250, 700) as u128;
        let tol_x = (GetSystemMetrics(SM_CXDOUBLECLK) / 2).clamp(4, 12);
        let tol_y = (GetSystemMetrics(SM_CYDOUBLECLK) / 2).clamp(4, 12);

        let mut is_double = false;
        LAST_CLICK.with(|cell| {
            if let Some((prev_time, px, py)) = cell.get() {
                let elapsed = now.duration_since(prev_time).as_millis();
                if elapsed <= max_ms && (x - px).abs() <= tol_x && (y - py).abs() <= tol_y {
                    is_double = true;
                    cell.set(None); // Prevent triple-click from toggling twice
                    return;
                }
            }
            cell.set(Some((now, x, y)));
        });

        if is_double {
            if let Some(tx) = CLICK_TX.get() {
                let _ = tx.send((x, y));
            }
        }
    }
    CallNextHookEx(None, n_code, wparam, lparam)
}

fn is_blank_desktop_double_click(uia: Option<&IUIAutomation>, x: i32, y: i32) -> bool {
    unsafe {
        if GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 || GetAsyncKeyState(VK_SHIFT.0 as i32) < 0 {
            return false;
        }

        let Some(def_view) = find_shell_def_view() else {
            return false;
        };
        let list_view = find_desktop_list_view(def_view);
        let def_parent = GetParent(def_view).unwrap_or_default();
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).unwrap_or_default();

        let clicked = WindowFromPoint(POINT { x, y });
        if clicked.0.is_null() {
            return false;
        }

        let matches_desktop = clicked == def_view
            || (!def_parent.0.is_null() && clicked == def_parent)
            || (!progman.0.is_null() && clicked == progman)
            || list_view.map(|lv| clicked == lv).unwrap_or(false);

        if !matches_desktop {
            return false;
        }

        // When icons are visible, use UI Automation hit-testing (zero injection, no sleep guess)
        // to ensure the cursor is strictly on empty desktop space rather than an icon or rename box.
        if let Some(lv) = list_view {
            if IsWindowVisible(lv).as_bool() {
                let Some(auto) = uia else {
                    return false;
                };
                let Ok(elem) = auto.ElementFromPoint(POINT { x, y }) else {
                    return false;
                };
                let Ok(ctrl_type) = elem.CurrentControlType() else {
                    return false;
                };
                return ctrl_type == UIA_ListControlTypeId || ctrl_type == UIA_PaneControlTypeId;
            }
        }

        true
    }
}

/// Starts the background worker that handles exact desktop hit-testing off the mouse hook callback.
/// The WH_MOUSE_LL hook itself is owned and dynamically installed/uninstalled by `hotkey.rs`.
pub fn start_desktop_double_click_worker<F>(on_toggled: F)
where
    F: Fn(bool) + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<(i32, i32)>();
    if CLICK_TX.set(tx).is_err() {
        return; // Already started
    }

    std::thread::spawn(move || {
        let _com = ComGuard::new();
        let uia: Option<IUIAutomation> =
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok() };

        while let Ok((x, y)) = rx.recv() {
            if !DOUBLE_CLICK_ENABLED.load(Ordering::Relaxed) {
                continue;
            }
            if is_blank_desktop_double_click(uia.as_ref(), x, y) {
                if let Ok(new_visible) = toggle_desktop_icons() {
                    on_toggled(new_visible);
                }
            }
        }
    });
}

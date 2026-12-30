use crate::platform::windows::desktop;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{mpsc, OnceLock};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LCONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, PostThreadMessageW, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

const VK_LMENU: u32 = 0xA4;
const VK_RMENU: u32 = 0xA5;
const VK_V: u32 = 0x56;
const WM_RECONFIGURE_HOOKS: u32 = WM_APP + 1;

/// 0 = Alt+V (hold), 1 = Right Alt (hold), 2 = Off (keyboard hook uninstalled)
static HOTKEY_MODE: AtomicU8 = AtomicU8::new(0);
static WANT_KB_HOOK: AtomicBool = AtomicBool::new(true);
static WANT_MOUSE_HOOK: AtomicBool = AtomicBool::new(true);
static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static PTT_ACTIVE: AtomicBool = AtomicBool::new(false);
static PTT_TX: OnceLock<mpsc::Sender<PttEvent>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PttEvent {
    Start,
    Stop,
}

fn parse_voice_mode(mode: &str) -> u8 {
    match mode {
        "right_alt" => 1,
        "off" => 2,
        _ => 0,
    }
}

/// Dynamically configures and installs/uninstalls global keyboard & mouse hooks.
/// When a feature is turned off, its underlying OS hook is completely removed.
pub fn configure_hooks(voice_mode: &str, desktop_dbl_click: bool) {
    let mode_val = parse_voice_mode(voice_mode);
    HOTKEY_MODE.store(mode_val, Ordering::Relaxed);
    WANT_KB_HOOK.store(mode_val != 2, Ordering::Relaxed);
    WANT_MOUSE_HOOK.store(desktop_dbl_click, Ordering::Relaxed);
    desktop::set_double_click_enabled(desktop_dbl_click);

    if mode_val == 2 && PTT_ACTIVE.swap(false, Ordering::SeqCst) {
        if let Some(tx) = PTT_TX.get() {
            let _ = tx.send(PttEvent::Stop);
        }
    }

    let tid = HOOK_THREAD_ID.load(Ordering::Relaxed);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_RECONFIGURE_HOOKS, WPARAM(0), LPARAM(0));
        }
    }
}

/// Cleanly stops the single hook thread and removes any installed global hooks.
pub fn shutdown_hooks() {
    let tid = HOOK_THREAD_ID.swap(0, Ordering::Relaxed);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn low_level_keyboard_proc(
    n_code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if n_code >= 0 {
        let msg = wparam.0 as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let vk = kb.vkCode;
        let mode = HOTKEY_MODE.load(Ordering::Relaxed);

        if mode == 1 {
            // Mode 1: Hold Right Alt (never intercept AltGr = LCtrl+RAlt, nor Shift+RAlt)
            if vk == VK_RMENU {
                let is_alt_gr = GetAsyncKeyState(VK_LCONTROL.0 as i32) < 0;
                let shift_held = GetAsyncKeyState(VK_SHIFT.0 as i32) < 0;
                if is_down {
                    if is_alt_gr || shift_held {
                        return CallNextHookEx(None, n_code, wparam, lparam);
                    }
                    if !PTT_ACTIVE.swap(true, Ordering::SeqCst) {
                        if let Some(tx) = PTT_TX.get() {
                            let _ = tx.send(PttEvent::Start);
                        }
                    }
                    // Swallow standalone Right Alt so it doesn't focus the active window's menu bar
                    return LRESULT(1);
                } else if is_up && PTT_ACTIVE.swap(false, Ordering::SeqCst) {
                    if let Some(tx) = PTT_TX.get() {
                        let _ = tx.send(PttEvent::Stop);
                    }
                    return LRESULT(1);
                }
            }
        } else if mode == 0 {
            // Mode 0: Hold Alt + V (query live modifier state so UAC never leaves Alt stuck)
            if vk == VK_LMENU || vk == VK_RMENU {
                if is_up && PTT_ACTIVE.swap(false, Ordering::SeqCst) {
                    if let Some(tx) = PTT_TX.get() {
                        let _ = tx.send(PttEvent::Stop);
                    }
                }
            } else if vk == VK_V {
                let alt_held = GetAsyncKeyState(VK_MENU.0 as i32) < 0;
                let ctrl_held = GetAsyncKeyState(VK_CONTROL.0 as i32) < 0;
                let shift_held = GetAsyncKeyState(VK_SHIFT.0 as i32) < 0;
                if is_down && alt_held && !ctrl_held && !shift_held {
                    if !PTT_ACTIVE.swap(true, Ordering::SeqCst) {
                        if let Some(tx) = PTT_TX.get() {
                            let _ = tx.send(PttEvent::Start);
                        }
                    }
                    return LRESULT(1);
                } else if is_up && PTT_ACTIVE.swap(false, Ordering::SeqCst) {
                    if let Some(tx) = PTT_TX.get() {
                        let _ = tx.send(PttEvent::Stop);
                    }
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, n_code, wparam, lparam)
}

unsafe fn sync_hooks(kb_hook: &mut Option<HHOOK>, mouse_hook: &mut Option<HHOOK>) {
    let want_kb = WANT_KB_HOOK.load(Ordering::Relaxed);
    if want_kb && kb_hook.is_none() {
        if let Ok(h) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), None, 0) {
            *kb_hook = Some(h);
        }
    } else if !want_kb {
        if let Some(h) = kb_hook.take() {
            let _ = UnhookWindowsHookEx(h);
        }
    }

    let want_mouse = WANT_MOUSE_HOOK.load(Ordering::Relaxed);
    if want_mouse && mouse_hook.is_none() {
        if let Ok(h) =
            SetWindowsHookExW(WH_MOUSE_LL, Some(desktop::low_level_mouse_proc), None, 0)
        {
            *mouse_hook = Some(h);
        }
    } else if !want_mouse {
        if let Some(h) = mouse_hook.take() {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

/// Starts a single shared Win32 message-loop thread that dynamically installs/uninstalls
/// both the optional push-to-talk keyboard hook and the optional desktop double-click mouse hook.
pub fn start_unified_hooks<F>(voice_mode: &str, desktop_dbl_click: bool, on_ptt: F)
where
    F: Fn(PttEvent) + Send + 'static,
{
    let mode_val = parse_voice_mode(voice_mode);
    HOTKEY_MODE.store(mode_val, Ordering::Relaxed);
    WANT_KB_HOOK.store(mode_val != 2, Ordering::Relaxed);
    WANT_MOUSE_HOOK.store(desktop_dbl_click, Ordering::Relaxed);
    desktop::set_double_click_enabled(desktop_dbl_click);

    let (tx, rx) = mpsc::channel::<PttEvent>();
    if PTT_TX.set(tx).is_err() {
        return;
    }

    std::thread::spawn(move || {
        while let Ok(evt) = rx.recv() {
            on_ptt(evt);
        }
    });

    std::thread::spawn(move || unsafe {
        let tid = GetCurrentThreadId();
        HOOK_THREAD_ID.store(tid, Ordering::Relaxed);

        let mut kb_hook: Option<HHOOK> = None;
        let mut mouse_hook: Option<HHOOK> = None;
        sync_hooks(&mut kb_hook, &mut mouse_hook);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_RECONFIGURE_HOOKS {
                sync_hooks(&mut kb_hook, &mut mouse_hook);
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Some(h) = kb_hook.take() {
            let _ = UnhookWindowsHookEx(h);
        }
        if let Some(h) = mouse_hook.take() {
            let _ = UnhookWindowsHookEx(h);
        }
    });
}

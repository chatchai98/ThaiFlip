use crate::convert::{
    LayoutTable, Target, ThaiLayout, ANSI_SCANCODES, EN, KEY_SLOTS,
};
use crate::{
    caret::ReadMode,
    detector::{convert_manual_smart, detect_boundary_suffix_multi, Detector},
    exclusions::{process_name, Exclusions},
    input::{
        grapheme_backspace_count, grapheme_deletion_plan, translate_vk, AutoAction, AutoKind,
    },
    overlay::{Hint, Overlay},
    preferences::{Preferences, Runtime},
    settings_window,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::{
            Com::*,
            DataExchange::*,
            LibraryLoader::GetModuleHandleW,
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
            SystemInformation::{GetLocalTime, GetTickCount64},
            Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken},
        },
        UI::{
            Accessibility::*, Controls::Dialogs::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

const TRAY: u32 = WM_APP + 1;
pub const OPEN_SETTINGS_EXTERNAL: u32 = WM_APP + 2;
const PAUSE: u32 = 1;
const EXIT: u32 = 2;
const TOGGLE_HINTS: u32 = 3;
const ADD_EXCLUSION: u32 = 4;
const OPEN_SETTINGS: u32 = 5;
const ABOUT: u32 = 6;
const ELEVATE_ADMIN: u32 = 7;
const REMOVE_EXCLUSION: u32 = 100;
const OWN_INPUT: usize = 0x54415448;
const CF_UNICODETEXT_ID: u32 = 13;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static PAUSED: AtomicBool = AtomicBool::new(false);
static AUTO_ENABLED: AtomicBool = AtomicBool::new(false);
static AUTO_LIVE_ENABLED: AtomicBool = AtomicBool::new(false);
// UI/hook thread primarily: keep locks tiny so try_lock in WH_KEYBOARD_LL never contends.
static OPTIONS: OnceLock<Arc<Mutex<Runtime>>> = OnceLock::new();

#[derive(Clone)]
struct ActionRequest {
    foreground: isize,
    focus: isize,
    epoch: u64,
    automatic: bool,
    approved_text: Option<String>,
}

impl ActionRequest {
    fn permits_text(&self, text: &str) -> bool {
        !self.automatic || self.approved_text.as_deref() == Some(text)
    }
}

enum FastTask {
    Auto {
        action: AutoAction,
        foreground: isize,
        focus: isize,
        before_hkl: isize,
        epoch: u64,
    },
    RemapChar(char),
}

struct FastUndo {
    before: String,
    after: String,
    before_hkl: isize,
    foreground: isize,
    focus: isize,
    stamp: UndoStamp,
}

static FAST_JOBS: OnceLock<mpsc::Sender<FastTask>> = OnceLock::new();
static LAST_FAST_UNDO: OnceLock<Mutex<Option<FastUndo>>> = OnceLock::new();
static HISTORY: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
static AUTO_JOBS: OnceLock<mpsc::Sender<ActionRequest>> = OnceLock::new();
static JOBS: OnceLock<mpsc::Sender<ActionRequest>> = OnceLock::new();
static WORKERS_STOP: AtomicBool = AtomicBool::new(false);
static HINTS: OnceLock<Mutex<mpsc::Receiver<Option<Hint>>>> = OnceLock::new();
static LAST_INPUT: AtomicU64 = AtomicU64::new(0);
static HINT_DURATION_MS: AtomicU64 = AtomicU64::new(3000);
static REVISION: AtomicU64 = AtomicU64::new(0);
static SHOW_HINTS: AtomicBool = AtomicBool::new(true);
static TRACK_MOUSE: AtomicBool = AtomicBool::new(false);
static EDIT_EPOCH: AtomicU64 = AtomicU64::new(0);
static LAST_CHECKED_FG: AtomicIsize = AtomicIsize::new(0);
static LAST_FG_ALLOWED: AtomicBool = AtomicBool::new(false);
static LAST_LAYOUT_HASH: AtomicU64 = AtomicU64::new(0);
static CONVERSION_COUNT: AtomicU64 = AtomicU64::new(0);
static DETECTED_LAYOUT_INFO: OnceLock<Mutex<String>> = OnceLock::new();
static SETTINGS: OnceLock<Mutex<Exclusions>> = OnceLock::new();

pub fn detected_layouts_summary() -> String {
    DETECTED_LAYOUT_INFO
        .get()
        .and_then(|s| s.lock().ok())
        .map(|s| s.clone())
        .unwrap_or_else(|| "QWERTY ⇄ เกษมณี (Kedmanee)".into())
}

thread_local! { static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) }; }

pub fn is_paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}

pub unsafe fn set_paused(paused: bool) {
    PAUSED.store(paused, Ordering::Relaxed);
    EDIT_EPOCH.fetch_add(1, Ordering::Relaxed);
    REVISION.fetch_add(1, Ordering::Relaxed);
    LAST_INPUT.store(0, Ordering::Relaxed);
    if let Some(mut state) = OPTIONS.get().and_then(|s| s.lock().ok()) {
        state.keys.interrupt();
    }
    update_tray_tooltip();
    settings_window::notify_pause_changed();
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

pub unsafe fn relaunch_as_admin(owner: HWND) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe_w = wide(&exe.to_string_lossy());
    let args = wide("--relaunch-admin");
    let res = ShellExecuteW(
        Some(owner),
        w!("runas"),
        PCWSTR(exe_w.as_ptr()),
        PCWSTR(args.as_ptr()),
        PCWSTR::null(),
        SW_SHOWNORMAL,
    );
    if (res.0 as usize) > 32 {
        let main = MAIN_HWND.load(Ordering::Relaxed);
        if main != 0 {
            let _ = PostMessageW(Some(HWND(main as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        PostQuitMessage(0);
        true
    } else {
        false
    }
}

pub fn conversion_count() -> u64 {
    CONVERSION_COUNT.load(Ordering::Relaxed)
}

pub fn excluded_apps_count() -> usize {
    SETTINGS
        .get()
        .and_then(|s| s.lock().ok())
        .map(|s| s.names().count())
        .unwrap_or(0)
}

pub unsafe fn open_exclusions_popup(owner: HWND, anchor_x: i32, anchor_y: i32) {
    let exclusions: Vec<String> = SETTINGS
        .get()
        .and_then(|s| s.lock().ok())
        .map(|s| s.names().cloned().collect())
        .unwrap_or_default();
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        ADD_EXCLUSION as usize,
        w!("+ เลือกไฟล์โปรแกรม (.exe) เพื่อยกเว้น..."),
    );
    if !exclusions.is_empty() {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        for (index, name) in exclusions.iter().enumerate() {
            let label = wide(&format!("นำออก: {}", name.replace('&', "&&")));
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                REMOVE_EXCLUSION as usize + index,
                PCWSTR(label.as_ptr()),
            );
        }
    }
    let command = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY,
        anchor_x,
        anchor_y,
        None,
        owner,
        None,
    );
    let _ = DestroyMenu(menu);
    if command.0 as u32 == ADD_EXCLUSION {
        choose_exclusion(owner);
    } else if let Some(name) = (command.0 as u32)
        .checked_sub(REMOVE_EXCLUSION)
        .and_then(|i| exclusions.get(i as usize))
    {
        set_exclusion(name, false);
    }
}

pub fn recent_history() -> Vec<String> {
    HISTORY
        .get()
        .and_then(|h| h.lock().ok())
        .map(|q| q.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn clear_history() {
    if let Some(mut q) = HISTORY.get().and_then(|h| h.lock().ok()) {
        q.clear();
    }
    CONVERSION_COUNT.store(0, Ordering::Relaxed);
    if let Some(mut rt) = OPTIONS.get().and_then(|s| s.lock().ok()) {
        rt.keys.clear_learned_ignores();
    }
    unsafe {
        settings_window::notify_history();
    }
}

fn push_history(mode_label: &str, from: &str, to: &str) {
    let from_clean: String = from.trim().chars().take(42).collect();
    let to_clean: String = to.trim().chars().take(42).collect();
    if from_clean.is_empty() || to_clean.is_empty() {
        return;
    }
    CONVERSION_COUNT.fetch_add(1, Ordering::Relaxed);
    let stamp = unsafe {
        let t = GetLocalTime();
        format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
    };
    let entry = format!("{stamp}  {from_clean} → {to_clean}  [{mode_label}]");
    let store = HISTORY.get_or_init(|| Mutex::new(VecDeque::with_capacity(32)));
    if let Ok(mut q) = store.lock() {
        q.push_front(entry);
        while q.len() > 30 {
            q.pop_back();
        }
    }
    unsafe {
        settings_window::notify_history();
    }
}

unsafe fn update_tray_tooltip() {
    let hwnd_val = MAIN_HWND.load(Ordering::Relaxed);
    if hwnd_val == 0 {
        return;
    }
    let hwnd = HWND(hwnd_val as *mut _);
    let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
    let icon = LoadIconW(Some(instance), PCWSTR(1usize as *const u16)).unwrap_or_default();
    let mut tray = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_TIP | NIF_ICON,
        hIcon: icon,
        ..Default::default()
    };
    let status = if PAUSED.load(Ordering::Relaxed) {
        "ThaiFlip: พักการทำงานชั่วคราว (Ctrl+CapsLock เพื่อเปิด)"
    } else {
        "ThaiFlip: เปิดใช้งานอยู่ (คลิกเพื่อตั้งค่า / ทดสอบ)"
    };
    let tip = wide(status);
    let len = tip.len().min(tray.szTip.len());
    tray.szTip[..len].copy_from_slice(&tip[..len]);
    let _ = Shell_NotifyIconW(NIM_MODIFY, &tray);
}

unsafe fn input_focus(foreground: HWND) -> isize {
    if foreground.0.is_null() {
        return 0;
    }
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if GetGUIThreadInfo(0, &mut info).is_ok() && !info.hwndFocus.0.is_null() {
        return info.hwndFocus.0 as isize;
    }
    if GetGUIThreadInfo(GetWindowThreadProcessId(foreground, None), &mut info).is_ok() {
        if !info.hwndFocus.0.is_null() {
            return info.hwndFocus.0 as isize;
        }
        if !info.hwndActive.0.is_null() {
            return info.hwndActive.0 as isize;
        }
    }
    foreground.0 as isize
}

unsafe fn active_hkl(foreground: HWND, focus: isize) -> HKL {
    let target_hwnd = if focus != 0 {
        HWND(focus as *mut _)
    } else {
        foreground
    };
    let tid = GetWindowThreadProcessId(target_hwnd, None);
    let hkl = GetKeyboardLayout(tid);
    if !hkl.0.is_null() {
        hkl
    } else {
        GetKeyboardLayout(GetWindowThreadProcessId(foreground, None))
    }
}

fn hkl_to_target(hkl: HKL) -> Option<Target> {
    match (hkl.0 as usize) & 0x03ff {
        0x1e => Some(Target::Thai),
        0x09 => Some(Target::English),
        _ => None,
    }
}

unsafe fn introspect_hkl_slots(hkl: HKL) -> [char; KEY_SLOTS] {
    let mut slots = ['\0'; KEY_SLOTS];
    let empty_state = [0u8; 256];
    let mut shift_state = [0u8; 256];
    shift_state[VK_SHIFT.0 as usize] = 0x80;
    for (i, &sc) in ANSI_SCANCODES.iter().enumerate() {
        let vk = MapVirtualKeyExW(sc, MAPVK_VSC_TO_VK_EX, Some(hkl));
        if vk == 0 {
            continue;
        }
        let mut out = [0u16; 4];
        if ToUnicodeEx(vk, sc, &empty_state, &mut out, 0x04, Some(hkl)) == 1 {
            if let Some(ch) = char::from_u32(out[0] as u32) {
                if !ch.is_control() {
                    slots[i] = ch;
                }
            }
        }
        let mut out_shift = [0u16; 4];
        if ToUnicodeEx(vk, sc, &shift_state, &mut out_shift, 0x04, Some(hkl)) == 1 {
            if let Some(ch) = char::from_u32(out_shift[0] as u32) {
                if !ch.is_control() {
                    slots[i + 47] = ch;
                }
            }
        }
    }
    slots
}

unsafe fn refresh_os_layouts_if_changed() {
    let count = GetKeyboardLayoutList(None);
    if count <= 0 {
        return;
    }
    let mut list = vec![HKL::default(); count as usize];
    let count = GetKeyboardLayoutList(Some(&mut list)).max(0) as usize;
    let slice = &list[..count];

    let mut hash = 0xcbf29ce484222325u64;
    for k in slice {
        hash ^= k.0 as usize as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    if LAST_LAYOUT_HASH.load(Ordering::Relaxed) == hash {
        return;
    }
    LAST_LAYOUT_HASH.store(hash, Ordering::Relaxed);

    let en_hkl = slice
        .iter()
        .copied()
        .find(|k| k.0 as u32 == 0x04090409)
        .or_else(|| slice.iter().copied().find(|k| (k.0 as usize & 0xffff) == 0x0409))
        .or_else(|| slice.iter().copied().find(|k| (k.0 as usize & 0x03ff) == 0x09));

    let en_slots = if let Some(eh) = en_hkl {
        let probed = introspect_hkl_slots(eh);
        if probed.iter().filter(|&&c| c.is_ascii_alphabetic()).count() >= 20 {
            probed
        } else {
            LayoutTable::kedmanee().en
        }
    } else {
        let mut arr = ['\0'; KEY_SLOTS];
        for (i, c) in EN.chars().take(KEY_SLOTS).enumerate() {
            arr[i] = c;
        }
        arr
    };
    let en_name = LayoutTable::identify_en_name(&en_slots);

    let mut th_tables = Vec::new();
    let mut th_names = Vec::new();
    for &k in slice {
        if (k.0 as usize & 0x03ff) == 0x1e {
            let th_slots = introspect_hkl_slots(k);
            let thai_count = th_slots
                .iter()
                .filter(|&&c| ('\u{0e01}'..='\u{0e4e}').contains(&c))
                .count();
            if thai_count >= 20 {
                let name = LayoutTable::identify_thai_name(&th_slots);
                if !th_names.contains(&name) {
                    th_names.push(name);
                }
                th_tables.push(LayoutTable {
                    en: en_slots,
                    th: th_slots,
                    hkl: k.0 as isize,
                    name,
                });
            }
        }
    }

    if th_tables.is_empty() {
        let mut fallback = LayoutTable::kedmanee();
        fallback.en = en_slots;
        th_names.push(fallback.name);
        th_tables.push(fallback);
    }

    let summary = format!("{en_name} ⇄ {}", th_names.join(", "));
    let info_slot = DETECTED_LAYOUT_INFO.get_or_init(|| Mutex::new(String::new()));
    if let Ok(mut guard) = info_slot.lock() {
        *guard = summary;
    }
    if let Some(mut rt) = OPTIONS.get().and_then(|s| s.lock().ok()) {
        rt.keys.set_os_layouts(th_tables);
    }
}

fn candidate_layouts_snapshot(active_hkl: isize) -> (Vec<LayoutTable>, ThaiLayout) {
    if let Some(rt) = OPTIONS.get().and_then(|s| s.lock().ok()) {
        (rt.keys.candidate_layouts(active_hkl), rt.keys.layout_mode())
    } else {
        (vec![LayoutTable::kedmanee()], ThaiLayout::Auto)
    }
}

unsafe fn process_allowed(foreground: HWND) -> bool {
    let Some(name) = process_name(foreground) else {
        return false;
    };
    SETTINGS
        .get()
        .and_then(|s| s.lock().ok())
        .is_some_and(|settings| !settings.contains(&name))
}

unsafe fn foreground_allowed_fast(foreground: HWND) -> bool {
    if foreground.0.is_null() {
        return false;
    }
    let raw = foreground.0 as isize;
    if LAST_CHECKED_FG.load(Ordering::Relaxed) == raw {
        return LAST_FG_ALLOWED.load(Ordering::Relaxed);
    }
    let allowed = process_allowed(foreground);
    LAST_FG_ALLOWED.store(allowed, Ordering::Relaxed);
    LAST_CHECKED_FG.store(raw, Ordering::Relaxed);
    allowed
}

unsafe fn update_foreground_policy() {
    let foreground = GetForegroundWindow();
    let _ = foreground_allowed_fast(foreground);
}

unsafe fn is_sensitive_native_focus(focus: isize) -> bool {
    if focus == 0 {
        return false;
    }
    let hwnd = HWND(focus as *mut _);
    let mut buf = [0u16; 32];
    let len = GetClassNameW(hwnd, &mut buf);
    if len <= 0 {
        return false;
    }
    let class = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
    if class == "edit" || class.starts_with("richedit") {
        return GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & (ES_PASSWORD as u32 | ES_READONLY as u32)
            != 0;
    }
    false
}

unsafe fn translate_key_os(vk: u16, scan: u32, shift: bool, hkl: HKL) -> Option<char> {
    let caps = (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0;
    let mut state = [0u8; 256];
    if shift {
        state[VK_SHIFT.0 as usize] = 0x80;
    }
    if caps {
        state[VK_CAPITAL.0 as usize] = 0x01;
    }
    let mut out = [0u16; 4];
    // Flag 0x04 = do not modify kernel dead-key state (Windows 10 1607+)
    let count = ToUnicodeEx(vk as u32, scan, &state, &mut out, 0x04, Some(hkl));
    if count == 1 {
        if let Some(ch) = char::from_u32(out[0] as u32) {
            if !ch.is_control() {
                return Some(ch);
            }
        }
    }
    hkl_to_target(hkl).and_then(|lang| translate_vk(vk, shift, caps, lang))
}

fn hint_time_active(last_input: u64, now: u64, duration: u64) -> bool {
    last_input != 0 && (350..duration).contains(&now.saturating_sub(last_input))
}

unsafe fn hints_active() -> bool {
    let fg = GetForegroundWindow();
    !PAUSED.load(Ordering::Relaxed)
        && foreground_allowed_fast(fg)
        && SHOW_HINTS.load(Ordering::Relaxed)
        && hint_time_active(
            LAST_INPUT.load(Ordering::Relaxed),
            GetTickCount64(),
            HINT_DURATION_MS.load(Ordering::Relaxed),
        )
}

unsafe fn update_overlay() {
    let mut newest = None;
    if let Some(receiver) = HINTS.get().and_then(|r| r.try_lock().ok()) {
        while let Ok(hint) = receiver.try_recv() {
            newest = Some(hint);
        }
    }
    let foreground = GetForegroundWindow();
    let focus = input_focus(foreground);
    let revision = REVISION.load(Ordering::Relaxed);
    let now = GetTickCount64();
    let active = hints_active();
    let language = match hkl_to_target(active_hkl(foreground, focus)) {
        Some(Target::Thai) => "TH",
        Some(Target::English) => "EN",
        None => "TH / EN",
    };
    OVERLAY.with_borrow_mut(|slot| {
        let Some(overlay) = slot.as_mut() else {
            return;
        };
        if !active || overlay.foreground != foreground.0 as isize || overlay.focus != focus {
            overlay.hide();
        }
        if let Some(hint) = newest {
            match hint {
                Some(mut hint)
                    if active
                        && hint.foreground == foreground.0 as isize
                        && hint.focus == focus
                        && hint.revision == revision =>
                {
                    if hint.suspicious {
                        if let Some(state) = OPTIONS.get().and_then(|s| s.lock().ok()) {
                            hint.label =
                                format!("{} · {}", state.preferences.shortcut.label(), hint.label);
                        }
                    }
                    overlay.show(&hint)
                }
                None => {
                    overlay.clear_warning(language, revision);
                    overlay.note_unavailable(now);
                }
                _ => {}
            }
        }
        if overlay.suspicious && overlay.revision != revision {
            overlay.clear_warning(language, revision);
        }
        overlay.expire_unavailable(now);
    });
}

unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0
        && matches!(
            wp.0 as u32,
            WM_LBUTTONDOWN
                | WM_RBUTTONDOWN
                | WM_MBUTTONDOWN
                | WM_XBUTTONDOWN
                | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
        )
    {
        LAST_INPUT.store(0, Ordering::Relaxed);
        REVISION.fetch_add(1, Ordering::Relaxed);
        EDIT_EPOCH.fetch_add(1, Ordering::Relaxed);
        if let Some(mut state) = OPTIONS.get().and_then(|s| s.try_lock().ok()) {
            state.keys.interrupt();
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

unsafe fn message(text: &str) {
    let text = wide(text);
    MessageBoxW(
        None,
        windows::core::PCWSTR(text.as_ptr()),
        w!("ThaiFlip"),
        MB_OK | MB_ICONINFORMATION,
    );
}

unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code < 0 {
        return CallNextHookEx(None, code, wp, lp);
    }
    let event = &*(lp.0 as *const KBDLLHOOKSTRUCT);
    if event.flags.contains(LLKHF_INJECTED) {
        if event.dwExtraInfo != OWN_INPUT {
            LAST_INPUT.store(0, Ordering::Relaxed);
            EDIT_EPOCH.fetch_add(1, Ordering::Relaxed);
            REVISION.fetch_add(1, Ordering::Relaxed);
            if let Some(mut state) = OPTIONS.get().and_then(|s| s.try_lock().ok()) {
                state.keys.interrupt();
            }
        }
        return CallNextHookEx(None, code, wp, lp);
    }
    let down = wp.0 == WM_KEYDOWN as usize || wp.0 == WM_SYSKEYDOWN as usize;
    let foreground = GetForegroundWindow();
    let focus = input_focus(foreground);
    let app_allowed = !foreground.0.is_null() && foreground_allowed_fast(foreground);
    let sensitive = down && is_sensitive_native_focus(focus);
    let eligible = !PAUSED.load(Ordering::Relaxed) && focus != 0 && app_allowed && !sensitive;

    let vk = crate::input::normalize_modifier(
        event.vkCode as u16,
        event.scanCode,
        event.flags.contains(LLKHF_EXTENDED),
    );
    let cur_hkl = active_hkl(foreground, focus);
    let cur_target = hkl_to_target(cur_hkl);

    let Some(mut state) = OPTIONS.get().and_then(|s| s.try_lock().ok()) else {
        return CallNextHookEx(None, code, wp, lp);
    };
    let shift_held = (state.keys.modifiers() & crate::input::SHIFT) != 0
        || matches!(vk, 16 | 160 | 161) && down;
    let typed_char = if down && eligible && crate::input::modifier(vk) == 0 {
        translate_key_os(vk, event.scanCode, shift_held, cur_hkl)
    } else {
        None
    };

    let now = GetTickCount64();
    let mut decision = state.keys.event_full(
        vk,
        down,
        now,
        focus,
        eligible,
        app_allowed || PAUSED.load(Ordering::Relaxed),
        typed_char,
        cur_target,
        cur_hkl.0 as isize,
    );
    drop(state);

    if decision.toggle_pause {
        let next = !PAUSED.load(Ordering::Relaxed);
        PAUSED.store(next, Ordering::Relaxed);
        LAST_INPUT.store(0, Ordering::Relaxed);
        EDIT_EPOCH.fetch_add(1, Ordering::Relaxed);
        REVISION.fetch_add(1, Ordering::Relaxed);
        let main = MAIN_HWND.load(Ordering::Relaxed);
        if main != 0 {
            let _ = PostMessageW(
                Some(HWND(main as *mut _)),
                settings_window::PAUSE_TOGGLED_MSG,
                WPARAM(0),
                LPARAM(0),
            );
        }
        return LRESULT(1);
    }

    if decision.invalidate {
        EDIT_EPOCH.fetch_add(1, Ordering::Relaxed);
    }
    if down {
        REVISION.fetch_add(1, Ordering::Relaxed);
        LAST_INPUT.store(
            if decision.typing && !decision.consume {
                now
            } else {
                0
            },
            Ordering::Relaxed,
        );
    }
    if decision.recorded {
        settings_window::notify_capture();
    }
    if decision.cancel_alt_menu {
        let releasing_alt = !down && vk == VK_LMENU.0;
        if send(&menu_mask_inputs(releasing_alt)) {
            decision.consume |= releasing_alt;
        } else {
            decision.trigger = false;
        }
    }

    if let Some(action) = decision.auto_action {
        LAST_INPUT.store(0, Ordering::Relaxed);
        let epoch = EDIT_EPOCH.load(Ordering::Relaxed);
        if let Some(tx) = FAST_JOBS.get() {
            let _ = tx.send(FastTask::Auto {
                action,
                foreground: foreground.0 as isize,
                focus,
                before_hkl: cur_hkl.0 as isize,
                epoch,
            });
        }
    } else if let Some(ch) = decision.remap_char {
        if let Some(tx) = FAST_JOBS.get() {
            let _ = tx.send(FastTask::RemapChar(ch));
        }
    } else if decision.trigger
        || (decision.completed_space
            && AUTO_ENABLED.load(Ordering::Relaxed)
            && TRACK_MOUSE.load(Ordering::Relaxed))
    {
        LAST_INPUT.store(0, Ordering::Relaxed);
        let request = ActionRequest {
            foreground: foreground.0 as isize,
            focus,
            epoch: EDIT_EPOCH.load(Ordering::Relaxed),
            automatic: !decision.trigger,
            approved_text: None,
        };
        let queue = if request.automatic { &AUTO_JOBS } else { &JOBS };
        let _ = queue.get().is_some_and(|tx| tx.send(request).is_ok());
    }
    if decision.consume {
        return LRESULT(1);
    }
    CallNextHookEx(None, code, wp, lp)
}

fn key(vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS, scan: u16) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                dwExtraInfo: OWN_INPUT,
                ..Default::default()
            },
        },
    }
}

unsafe fn send(inputs: &[INPUT]) -> bool {
    if inputs.is_empty() {
        return true;
    }
    SendInput(inputs, std::mem::size_of::<INPUT>() as i32) == inputs.len() as u32
}

fn is_grapheme_backspace_process(name: &str) -> bool {
    matches!(
        name,
        "windowsterminal.exe"
            | "wt.exe"
            | "conhost.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "wezterm-gui.exe"
            | "alacritty.exe"
            | "mintty.exe"
            | "tabby.exe"
            | "hyper.exe"
            | "kitty.exe"
            | "rio.exe"
            | "ghostty.exe"
            | "warp.exe"
            | "conemu64.exe"
            | "conemu.exe"
            | "cmder.exe"
            | "fluentterminal.app.exe"
    )
}

unsafe fn uses_grapheme_backspace(foreground: HWND) -> bool {
    process_name(foreground).is_some_and(|name| is_grapheme_backspace_process(&name))
}

fn build_backspace_and_unicode(backspaces: usize, replacement: &str) -> Vec<INPUT> {
    let mut inputs = Vec::with_capacity((backspaces + replacement.len()) * 2);
    for _ in 0..backspaces {
        inputs.push(key(VK_BACK, KEYBD_EVENT_FLAGS(0), 0));
        inputs.push(key(VK_BACK, KEYEVENTF_KEYUP, 0));
    }
    for unit in replacement.encode_utf16() {
        inputs.push(key(VIRTUAL_KEY(0), KEYEVENTF_UNICODE, unit));
        inputs.push(key(VIRTUAL_KEY(0), KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, unit));
    }
    inputs
}

fn menu_mask_inputs(release_alt: bool) -> Vec<INPUT> {
    let mask = VIRTUAL_KEY(0xE8);
    let mut inputs = vec![
        key(mask, KEYBD_EVENT_FLAGS(0), 0),
        key(mask, KEYEVENTF_KEYUP, 0),
    ];
    if release_alt {
        inputs.push(key(VK_LMENU, KEYEVENTF_KEYUP, 0));
    }
    inputs
}

unsafe fn target_layout_preferred(target: Target, preferred_hkl: isize) -> Option<HKL> {
    if target == Target::Thai && preferred_hkl != 0 {
        return Some(HKL(preferred_hkl as *mut _));
    }
    let (exact_id, lang_id, primary_id, klid) = match target {
        Target::Thai => (0x041e041eu32, 0x041eusize, 0x1eusize, w!("0000041E")),
        Target::English => (0x04090409u32, 0x0409usize, 0x09usize, w!("00000409")),
    };
    let count = GetKeyboardLayoutList(None);
    if count > 0 {
        let mut layouts = vec![HKL::default(); count as usize];
        let count = GetKeyboardLayoutList(Some(&mut layouts)).max(0) as usize;
        let slice = &layouts[..count];
        if let Some(&k) = slice.iter().find(|k| k.0 as u32 == exact_id) {
            return Some(k);
        }
        if let Some(&k) = slice.iter().find(|k| (k.0 as usize & 0xffff) == lang_id) {
            return Some(k);
        }
        if let Some(&k) = slice.iter().find(|k| (k.0 as usize & 0x03ff) == primary_id) {
            return Some(k);
        }
    }
    let loaded = LoadKeyboardLayoutW(klid, KLF_NOTELLSHELL);
    loaded.ok().filter(|k| !k.0.is_null())
}

unsafe fn request_layout_switch(foreground: HWND, focus: isize, layout: HKL) {
    if layout.0.is_null() {
        return;
    }
    // Post WM_INPUTLANGCHANGEREQUEST to the focused child window (e.g. Windows 11 Notepad's
    // RichEditD2DPT tab thread or UWP CoreWindow), and also to the top-level window if distinct.
    if focus != 0 {
        let f_hwnd = HWND(focus as *mut _);
        let _ = PostMessageW(
            Some(f_hwnd),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(layout.0 as isize),
        );
    }
    if !foreground.0.is_null() && foreground.0 as isize != focus {
        let _ = PostMessageW(
            Some(foreground),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(layout.0 as isize),
        );
    }
}

unsafe fn emit_replacement(
    foreground: HWND,
    focus: isize,
    word: &crate::caret::Word,
    replacement: &str,
    layout: Option<HKL>,
) -> bool {
    let delivered = match word.replace_native(replacement) {
        Some(delivered) => delivered,
        None => {
            let inputs: Vec<_> = replacement
                .encode_utf16()
                .flat_map(|unit| {
                    [
                        key(VIRTUAL_KEY(0), KEYEVENTF_UNICODE, unit),
                        key(VIRTUAL_KEY(0), KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, unit),
                    ]
                })
                .collect();
            send(&inputs)
        }
    };
    if !delivered {
        return false;
    }
    if let Some(layout) = layout {
        request_layout_switch(foreground, focus, layout);
    }
    true
}

/// Safely reads currently highlighted text via Ctrl+C while preserving original clipboard text.
unsafe fn read_selected_via_clipboard(foreground: HWND) -> Option<String> {
    if foreground.0.is_null() || GetForegroundWindow() != foreground {
        return None;
    }
    // Backup existing Unicode text on clipboard
    let mut saved_clipboard: Option<Vec<u16>> = None;
    if OpenClipboard(None).is_ok() {
        if let Ok(handle) = GetClipboardData(CF_UNICODETEXT_ID) {
            if !handle.0.is_null() {
                let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0usize;
                    while len < 65536 && *ptr.add(len) != 0 {
                        len += 1;
                    }
                    saved_clipboard = Some(std::slice::from_raw_parts(ptr, len + 1).to_vec());
                    let _ = GlobalUnlock(HGLOBAL(handle.0));
                }
            }
        }
        let _ = EmptyClipboard();
        let _ = CloseClipboard();
    }

    let seq_before = GetClipboardSequenceNumber();
    // Inject Ctrl+C with OWN_INPUT so hook ignores it
    let copy_inputs = [
        key(VK_LCONTROL, KEYBD_EVENT_FLAGS(0), 0),
        key(VIRTUAL_KEY(b'C' as u16), KEYBD_EVENT_FLAGS(0), 0),
        key(VIRTUAL_KEY(b'C' as u16), KEYEVENTF_KEYUP, 0),
        key(VK_LCONTROL, KEYEVENTF_KEYUP, 0),
    ];
    let _ = send(&copy_inputs);

    let deadline = Instant::now() + Duration::from_millis(75);
    while Instant::now() < deadline && GetClipboardSequenceNumber() == seq_before {
        thread::sleep(Duration::from_millis(5));
    }

    let mut copied: Option<String> = None;
    if OpenClipboard(None).is_ok() {
        if GetClipboardSequenceNumber() != seq_before {
            if let Ok(handle) = GetClipboardData(CF_UNICODETEXT_ID) {
                if !handle.0.is_null() {
                    let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
                    if !ptr.is_null() {
                        let mut len = 0usize;
                        while len <= 1024 && *ptr.add(len) != 0 {
                            len += 1;
                        }
                        if len > 0 && len <= 512 {
                            copied = String::from_utf16(std::slice::from_raw_parts(ptr, len)).ok();
                        }
                        let _ = GlobalUnlock(HGLOBAL(handle.0));
                    }
                }
            }
        }
        // Restore original clipboard immediately
        let _ = EmptyClipboard();
        if let Some(orig) = saved_clipboard {
            if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, orig.len() * 2) {
                let dst = GlobalLock(mem) as *mut u16;
                if !dst.is_null() {
                    std::ptr::copy_nonoverlapping(orig.as_ptr(), dst, orig.len());
                    let _ = GlobalUnlock(mem);
                    let _ = SetClipboardData(CF_UNICODETEXT_ID, Some(HANDLE(mem.0)));
                }
            }
        }
        let _ = CloseClipboard();
    }
    copied.filter(|s| !s.trim().is_empty())
}

struct UndoStamp {
    epoch: u64,
    deadline: Instant,
}

impl UndoStamp {
    fn valid(&self, epoch: u64, now: Instant) -> bool {
        self.epoch == epoch && now < self.deadline
    }
}

struct Undo {
    before: crate::caret::Word,
    replacement: String,
    layout: HKL,
    foreground: isize,
    stamp: UndoStamp,
}

unsafe fn approve_auto(
    automation: &IUIAutomation,
    detector: &Detector,
    mut request: ActionRequest,
) -> Option<ActionRequest> {
    let foreground = HWND(request.foreground as *mut _);
    let current = || {
        request.automatic
            && !PAUSED.load(Ordering::Relaxed)
            && AUTO_ENABLED.load(Ordering::Relaxed)
            && TRACK_MOUSE.load(Ordering::Relaxed)
            && EDIT_EPOCH.load(Ordering::Relaxed) == request.epoch
            && GetForegroundWindow() == foreground
            && input_focus(foreground) == request.focus
    };
    if !current() || !process_allowed(foreground) {
        return None;
    }
    let deadline = Instant::now() + Duration::from_millis(150);
    let word = loop {
        if !current() {
            return None;
        }
        if let Some(word) =
            crate::caret::read_word_mode(automation, foreground, crate::caret::ReadMode::Completed)
                .ok()?
        {
            break word;
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(10));
    };
    let cur_hkl = active_hkl(foreground, request.focus).0 as isize;
    let (layouts, _) = candidate_layouts_snapshot(cur_hkl);
    detector.replacement_with_layouts(&word.text, true, &layouts)?;
    if !current() || !process_allowed(foreground) {
        return None;
    }
    request.approved_text = Some(word.text);
    Some(request)
}

unsafe fn handle_action(
    automation: &IUIAutomation,
    request: ActionRequest,
    undo: &mut Option<Undo>,
) -> windows::core::Result<bool> {
    let foreground = HWND(request.foreground as *mut _);
    if EDIT_EPOCH.load(Ordering::Relaxed) != request.epoch
        || GetForegroundWindow() != foreground
        || input_focus(foreground) != request.focus
    {
        return Ok(false);
    }
    let password = || {
        automation
            .GetFocusedElement()
            .and_then(|element| element.CurrentIsPassword())
            .map(|value| value.as_bool())
    };
    if PAUSED.load(Ordering::Relaxed)
        || !process_allowed(foreground)
        || is_sensitive_native_focus(request.focus)
        || password() == Ok(true)
    {
        *undo = None;
        return Ok(false);
    }
    if request.automatic
        && (!AUTO_ENABLED.load(Ordering::Relaxed) || !TRACK_MOUSE.load(Ordering::Relaxed))
    {
        return Ok(false);
    }

    // Wait briefly only for Ctrl/Alt/Win release (Shift is safe for Shift+Backspace!)
    let release_deadline = Instant::now() + Duration::from_millis(500);
    while [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
        .iter()
        .any(|k| GetAsyncKeyState(k.0 as i32) < 0)
    {
        if Instant::now() >= release_deadline
            || EDIT_EPOCH.load(Ordering::Relaxed) != request.epoch
            || GetForegroundWindow() != foreground
        {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(10));
    }

    // 1. Check FastUndo (reverts Live Auto, Space/Enter Auto, or Buffer-based manual conversions!)
    if !request.automatic {
        if let Some(fast_undo_slot) = LAST_FAST_UNDO.get() {
            if let Ok(mut guard) = fast_undo_slot.lock() {
                if let Some(prev_fast) = guard.take() {
                    if prev_fast.stamp.valid(request.epoch, Instant::now())
                        && prev_fast.foreground == request.foreground
                        && prev_fast.focus == request.focus
                    {
                        let bs = if uses_grapheme_backspace(foreground) {
                            grapheme_backspace_count(&prev_fast.after)
                        } else {
                            prev_fast.after.chars().count()
                        };
                        let inputs = build_backspace_and_unicode(bs, &prev_fast.before);
                        if send(&inputs) {
                            let orig_hkl = HKL(prev_fast.before_hkl as *mut _);
                            request_layout_switch(foreground, request.focus, orig_hkl);
                            if let Some(mut state) = OPTIONS.get().and_then(|s| s.lock().ok()) {
                                let tgt = hkl_to_target(orig_hkl).unwrap_or(Target::English);
                                let tbl = state
                                    .keys
                                    .candidate_layouts(orig_hkl.0 as isize)
                                    .into_iter()
                                    .next()
                                    .unwrap_or_else(LayoutTable::kedmanee);
                                state.keys.note_conversion(
                                    request.focus,
                                    &prev_fast.before,
                                    tgt,
                                    tbl,
                                    GetTickCount64(),
                                    true, // Suppress auto-reconversion!
                                );
                            }
                            push_history("ย้อนกลับ", &prev_fast.after, &prev_fast.before);
                            return Ok(true);
                        }
                    }
                }
            }
        }
    }

    // 2. Check UIA/Native Undo
    if let Some(previous) = if request.automatic { None } else { undo.take() } {
        if previous.stamp.valid(request.epoch, Instant::now())
            && !request.automatic
            && previous.foreground == request.foreground
            && TRACK_MOUSE.load(Ordering::Relaxed)
        {
            if let Some(after) = crate::caret::read_word_mode(
                automation,
                foreground,
                ReadMode::Suffix(previous.replacement.chars().count()),
            )?
            {
                if previous
                    .before
                    .matches_replacement(automation, &after, &previous.replacement)?
                    && process_allowed(foreground)
                    && EDIT_EPOCH.load(Ordering::Relaxed) == request.epoch
                    && after.select_if_unchanged(automation, foreground)?
                {
                    if EDIT_EPOCH.load(Ordering::Relaxed) != request.epoch
                        || GetForegroundWindow() != foreground
                        || input_focus(foreground) != request.focus
                    {
                        return Ok(false);
                    }
                    let before_txt = previous.before.text.clone();
                    let repl_txt = previous.replacement.clone();
                    if !emit_replacement(
                        foreground,
                        request.focus,
                        &after,
                        &before_txt,
                        Some(previous.layout),
                    ) {
                        return Ok(false);
                    }
                    if let Some(mut state) = OPTIONS.get().and_then(|s| s.lock().ok()) {
                        let tgt = hkl_to_target(previous.layout).unwrap_or(Target::English);
                        let tbl = state
                            .keys
                            .candidate_layouts(previous.layout.0 as isize)
                            .into_iter()
                            .next()
                            .unwrap_or_else(LayoutTable::kedmanee);
                        state.keys.note_conversion(
                            request.focus,
                            &before_txt,
                            tgt,
                            tbl,
                            GetTickCount64(),
                            true,
                        );
                    }
                    push_history("ย้อนกลับ", &repl_txt, &before_txt);
                    return Ok(true);
                }
            }
        }
    }

    // 3. Read word via Native Edit / UIA (checking Selected text first on manual trigger!)
    let mut found_word: Option<(crate::caret::Word, ReadMode)> = None;
    if !request.automatic {
        if let Ok(Some(w)) =
            crate::caret::read_word_mode(automation, foreground, ReadMode::Selected)
        {
            found_word = Some((w, ReadMode::Selected));
        }
    }
    if found_word.is_none() {
        let primary_mode = if request.automatic {
            ReadMode::Completed
        } else {
            ReadMode::Current
        };
        if let Ok(Some(w)) = crate::caret::read_word_mode(automation, foreground, primary_mode) {
            found_word = Some((w, primary_mode));
        } else if !request.automatic {
            if let Ok(Some(w)) =
                crate::caret::read_word_mode(automation, foreground, ReadMode::Completed)
            {
                found_word = Some((w, ReadMode::Completed));
            }
        }
    }

    let original_layout = active_hkl(foreground, request.focus);
    let (cand_layouts, layout_mode) = candidate_layouts_snapshot(original_layout.0 as isize);
    let auto_detect_all = layout_mode == ThaiLayout::Auto && !request.automatic;

    if let Some((mut word, mode)) = found_word {
        if request.permits_text(&word.text) {
            let phrase = if !request.automatic && mode != ReadMode::Selected {
                crate::caret::read_word_mode(automation, foreground, ReadMode::Context)
                    .ok()
                    .flatten()
                    .and_then(|context| {
                        let (span, replacement, layout) = crate::detector::manual_english_phrase(
                            &context.text,
                            &cand_layouts,
                            auto_detect_all,
                        )?;
                        if !span.ends_with(&word.text) {
                            return None;
                        }
                        let suffix = crate::caret::read_word_mode(
                            automation,
                            foreground,
                            ReadMode::Suffix(span.chars().count()),
                        )
                        .ok()??;
                        (suffix.text == span).then_some((suffix, replacement, layout))
                    })
            } else {
                None
            };
            let conversion = if let Some((suffix, replacement, layout)) = phrase {
                word = suffix;
                Some((replacement, Target::English, layout))
            } else {
                convert_manual_smart(&word.text, &cand_layouts, auto_detect_all)
            };
            if let Some((replacement, target, matched_table)) = conversion {
                let layout = target_layout_preferred(target, matched_table.hkl);
                if process_allowed(foreground)
                    && EDIT_EPOCH.load(Ordering::Relaxed) == request.epoch
                    && input_focus(foreground) == request.focus
                    && word.select_if_unchanged(automation, foreground).unwrap_or(false)
                    && EDIT_EPOCH.load(Ordering::Relaxed) == request.epoch
                    && GetForegroundWindow() == foreground
                    && input_focus(foreground) == request.focus
                {
                    let orig_text = word.text.clone();
                    if emit_replacement(foreground, request.focus, &word, &replacement, layout) {
                        if let Some(mut state) = OPTIONS.get().and_then(|s| s.lock().ok()) {
                            state.keys.note_conversion(
                                request.focus,
                                &replacement,
                                target,
                                matched_table,
                                GetTickCount64(),
                                !request.automatic,
                            );
                        }
                        let label = if request.automatic {
                            "อัตโนมัติ · Space"
                        } else if mode == ReadMode::Selected {
                            "คีย์ลัด · คลุมดำ"
                        } else {
                            "คีย์ลัด"
                        };
                        push_history(label, &orig_text, &replacement);
                        if TRACK_MOUSE.load(Ordering::Relaxed) {
                            *undo = Some(Undo {
                                before: word,
                                replacement,
                                layout: original_layout,
                                foreground: request.foreground,
                                stamp: UndoStamp {
                                    epoch: request.epoch,
                                    deadline: Instant::now() + Duration::from_secs(10),
                                },
                            });
                        }
                        return Ok(true);
                    }
                }
            }
        }
        // A stale or unselectable range must not fall through to blind Backspace events.
        return Ok(false);
    }

    // 4. Universal Manual Fallback: Live TypingBuffer -> Clipboard-Preserving Selection!
    if !request.automatic
        && EDIT_EPOCH.load(Ordering::Relaxed) == request.epoch
        && GetForegroundWindow() == foreground
        && input_focus(foreground) == request.focus
        && password() == Ok(false)
    {
        let buf_candidate = OPTIONS
            .get()
            .and_then(|s| s.lock().ok())
            .and_then(|state| state.keys.manual_candidate(request.focus));

        if let Some((buf_text, full_backspaces, preceded_by_space)) = buf_candidate {
            let suffix_hit = detect_boundary_suffix_multi(&buf_text, &cand_layouts)
                .filter(|(span, _, _, _)| span.len() < buf_text.len())
                .map(|(span, repl, tgt, tbl)| {
                    (
                        span.to_owned(),
                        span.chars().count(),
                        repl,
                        tgt,
                        tbl.clone(),
                    )
                });
            let resolved = suffix_hit.or_else(|| {
                convert_manual_smart(&buf_text, &cand_layouts, true)
                    .map(|(repl, tgt, tbl)| (buf_text.clone(), full_backspaces, repl, tgt, tbl))
            });
            if let Some((orig_span, backspaces, replacement, target, matched_table)) = resolved {
                let before_hkl = original_layout;
                let (effective_bs, effective_text) = if uses_grapheme_backspace(foreground) {
                    let (gbs, gprefix) =
                        grapheme_deletion_plan(&buf_text, &orig_span, preceded_by_space);
                    let text = if gprefix.is_empty() {
                        replacement.clone()
                    } else {
                        format!("{gprefix}{replacement}")
                    };
                    (gbs, text)
                } else {
                    (backspaces, replacement.clone())
                };
                let inputs = build_backspace_and_unicode(effective_bs, &effective_text);
                if EDIT_EPOCH.load(Ordering::Relaxed) == request.epoch
                    && GetForegroundWindow() == foreground
                    && input_focus(foreground) == request.focus
                    && send(&inputs)
                {
                    if let Some(layout) = target_layout_preferred(target, matched_table.hkl) {
                        request_layout_switch(foreground, request.focus, layout);
                    }
                    if let Some(mut state) = OPTIONS.get().and_then(|s| s.lock().ok()) {
                        state.keys.note_conversion(
                            request.focus,
                            &replacement,
                            target,
                            matched_table,
                            GetTickCount64(),
                            true,
                        );
                    }
                    if let Some(slot) = LAST_FAST_UNDO.get() {
                        if let Ok(mut g) = slot.lock() {
                            *g = Some(FastUndo {
                                before: orig_span.clone(),
                                after: replacement.clone(),
                                before_hkl: before_hkl.0 as isize,
                                foreground: request.foreground,
                                focus: request.focus,
                                stamp: UndoStamp {
                                    epoch: request.epoch,
                                    deadline: Instant::now() + Duration::from_secs(10),
                                },
                            });
                        }
                    }
                    push_history("คีย์ลัด", &orig_span, &replacement);
                    return Ok(true);
                }
            }
        } else if !is_sensitive_native_focus(request.focus) {
            if let Some(selected_text) = read_selected_via_clipboard(foreground) {
                if let Some((replacement, target, matched_table)) =
                    convert_manual_smart(&selected_text, &cand_layouts, true)
                {
                    let inputs = build_backspace_and_unicode(0, &replacement);
                    if EDIT_EPOCH.load(Ordering::Relaxed) == request.epoch
                        && GetForegroundWindow() == foreground
                        && input_focus(foreground) == request.focus
                        && send(&inputs)
                    {
                        if let Some(layout) = target_layout_preferred(target, matched_table.hkl) {
                            request_layout_switch(foreground, request.focus, layout);
                        }
                        push_history("คีย์ลัด · คลุมดำ", &selected_text, &replacement);
                        return Ok(true);
                    }
                }
            }
        }
    }

    Ok(false)
}

unsafe fn inspect_word(automation: &IUIAutomation, detector: &Detector) -> Option<Hint> {
    if !hints_active() {
        return None;
    }
    let foreground = GetForegroundWindow();
    let focus = input_focus(foreground);
    if focus == 0 || !process_allowed(foreground) {
        return None;
    }
    let revision = REVISION.load(Ordering::Relaxed);
    let word = match crate::caret::read_word(automation, foreground).ok()? {
        Some(word) => word,
        None => {
            crate::caret::read_word_mode(automation, foreground, crate::caret::ReadMode::Completed)
                .ok()??
        }
    };
    let cur_hkl = active_hkl(foreground, focus);
    let (cand_layouts, _) = candidate_layouts_snapshot(cur_hkl.0 as isize);
    let (replacement, target, suspicious) =
        detector.suspicious_with_layouts(&word.text, &cand_layouts)?;
    let point = word.position(foreground)?;
    let language = match hkl_to_target(cur_hkl)? {
        Target::Thai => "TH",
        Target::English => "EN",
    };
    let label = if suspicious {
        let short: String = replacement.trim().chars().take(32).collect();
        format!(
            "{}? · {}{}",
            if target == Target::Thai { "TH" } else { "EN" },
            short,
            if replacement.trim().chars().count() > 32 {
                "…"
            } else {
                ""
            }
        )
    } else {
        language.to_owned()
    };
    if !process_allowed(foreground)
        || input_focus(foreground) != focus
        || !word.is_current(automation, foreground).ok()?
        || !hints_active()
        || GetForegroundWindow() != foreground
        || REVISION.load(Ordering::Relaxed) != revision
    {
        return None;
    }
    Some(Hint {
        foreground: foreground.0 as isize,
        focus,
        revision,
        point,
        label,
        suspicious,
    })
}

unsafe fn set_exclusion(name: &str, excluded: bool) {
    let Some(mut settings) = SETTINGS.get().and_then(|s| s.lock().ok()) else {
        message("Exclusion settings are unavailable.");
        return;
    };
    let saved = settings.set(name, excluded);
    drop(settings);
    if let Err(error) = saved {
        message(&format!(
            "Cannot save excluded-apps.txt. The list was not changed.\n{error}"
        ));
    }
    LAST_CHECKED_FG.store(0, Ordering::Relaxed);
    EDIT_EPOCH.fetch_add(1, Ordering::Relaxed);
    update_foreground_policy();
    update_overlay();
}

unsafe fn choose_exclusion(owner: HWND) {
    let mut filename = vec![0u16; 32768];
    let filter = wide("Applications (*.exe)\0*.exe\0");
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: PWSTR(filename.as_mut_ptr()),
        nMaxFile: filename.len() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrTitle: w!("เลือกโปรแกรมที่ต้องการยกเว้นจาก ThaiFlip"),
        Flags: OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_EXPLORER,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut dialog).as_bool() {
        let end = filename
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(filename.len());
        if let Ok(path) = String::from_utf16(&filename[..end]) {
            if let Some(name) = std::path::Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
            {
                set_exclusion(name, true);
            }
        }
    } else if CommDlgExtendedError().0 != 0 {
        message("Cannot open the application picker.");
    }
}

pub unsafe fn sync_preferences_to_atomics() {
    if let Some(mut runtime) = OPTIONS.get().and_then(|s| s.lock().ok()) {
        let prefs = runtime.preferences.clone();
        runtime.keys.set_auto_modes(prefs.auto, prefs.auto_live);
        runtime.keys.set_layout_mode(prefs.thai_layout);
        HINT_DURATION_MS.store(u64::from(prefs.hint_seconds) * 1000, Ordering::Relaxed);
        SHOW_HINTS.store(prefs.show_hints, Ordering::Relaxed);
        AUTO_ENABLED.store(prefs.auto, Ordering::Relaxed);
        AUTO_LIVE_ENABLED.store(prefs.auto_live, Ordering::Relaxed);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == OPEN_SETTINGS_EXTERNAL {
        if let Some(shared) = OPTIONS.get() {
            let _ = settings_window::open(hwnd, shared.clone());
        }
        return LRESULT(0);
    }
    if msg == settings_window::PAUSE_TOGGLED_MSG {
        update_tray_tooltip();
        update_overlay();
        settings_window::notify_pause_changed();
        return LRESULT(0);
    }
    if msg == settings_window::SETTINGS_CHANGED {
        sync_preferences_to_atomics();
        EDIT_EPOCH.fetch_add(1, Ordering::Relaxed);
        REVISION.fetch_add(1, Ordering::Relaxed);
        LAST_INPUT.store(0, Ordering::Relaxed);
        update_overlay();
        return LRESULT(0);
    }
    if msg == WM_TIMER {
        refresh_os_layouts_if_changed();
        update_foreground_policy();
        update_overlay();
        return LRESULT(0);
    }
    if msg == TRAY {
        let event = lp.0 as u32;
        if event == WM_LBUTTONDBLCLK {
            if let Some(shared) = OPTIONS.get() {
                let _ = settings_window::open(hwnd, shared.clone());
            }
            return LRESULT(0);
        }
        if event == WM_LBUTTONUP {
            if let Some(shared) = OPTIONS.get() {
                let _ = settings_window::open(hwnd, shared.clone());
            }
            return LRESULT(0);
        }
        if event == WM_RBUTTONUP {
            let previous_foreground = GetForegroundWindow();
            let exclusions: Vec<String> = SETTINGS
                .get()
                .and_then(|s| s.lock().ok())
                .map(|s| s.names().cloned().collect())
                .unwrap_or_default();
            if let Ok(menu) = CreatePopupMenu() {
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    OPEN_SETTINGS as usize,
                    w!("เปิดหน้าต่างตั้งค่า / ทดสอบ..."),
                );
                let pause_label = if PAUSED.load(Ordering::Relaxed) {
                    w!("เปิดการทำงานต่อ (Ctrl+CapsLock)")
                } else {
                    w!("พักการทำงานชั่วคราว (Ctrl+CapsLock)")
                };
                let _ = AppendMenuW(menu, MF_STRING, PAUSE as usize, pause_label);
                let hint_label = if SHOW_HINTS.load(Ordering::Relaxed) {
                    w!("ซ่อนป้ายข้างเคอร์เซอร์")
                } else {
                    w!("แสดงป้ายข้างเคอร์เซอร์")
                };
                let _ = AppendMenuW(menu, MF_STRING, TOGGLE_HINTS as usize, hint_label);
                if !is_elevated() {
                    let _ = AppendMenuW(
                        menu,
                        MF_STRING,
                        ELEVATE_ADMIN as usize,
                        w!("เปิดใหม่ในโหมด Admin (รองรับทุกหน้าต่าง)"),
                    );
                }
                if let Ok(submenu) = CreatePopupMenu() {
                    let _ = AppendMenuW(
                        submenu,
                        MF_STRING,
                        ADD_EXCLUSION as usize,
                        w!("เพิ่มโปรแกรมที่ยกเว้น..."),
                    );
                    for (index, name) in exclusions.iter().enumerate() {
                        let label = wide(&format!("นำออก: {}", name.replace('&', "&&")));
                        let _ = AppendMenuW(
                            submenu,
                            MF_STRING,
                            REMOVE_EXCLUSION as usize + index,
                            PCWSTR(label.as_ptr()),
                        );
                    }
                    let _ = AppendMenuW(menu, MF_POPUP, submenu.0 as usize, w!("โปรแกรมที่ยกเว้น"));
                }
                let _ = AppendMenuW(menu, MF_STRING, ABOUT as usize, w!("เกี่ยวกับ ThaiFlip"));
                let _ = AppendMenuW(menu, MF_STRING, EXIT as usize, w!("ออกจากโปรแกรม"));
                let mut point = POINT::default();
                let _ = GetCursorPos(&mut point);
                let _ = SetForegroundWindow(hwnd);
                let command = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_NONOTIFY,
                    point.x,
                    point.y,
                    None,
                    hwnd,
                    None,
                );
                if command.0 as u32 == PAUSE {
                    set_paused(!PAUSED.load(Ordering::Relaxed));
                    update_overlay();
                } else if command.0 as u32 == TOGGLE_HINTS {
                    let next = !SHOW_HINTS.load(Ordering::Relaxed);
                    SHOW_HINTS.store(next, Ordering::Relaxed);
                    if let Some(mut rt) = OPTIONS.get().and_then(|s| s.lock().ok()) {
                        rt.preferences.show_hints = next;
                        let _ = rt.preferences.save();
                    }
                    update_overlay();
                } else if command.0 as u32 == ELEVATE_ADMIN {
                    let _ = relaunch_as_admin(hwnd);
                } else if command.0 as u32 == ADD_EXCLUSION {
                    choose_exclusion(hwnd);
                } else if command.0 as u32 == OPEN_SETTINGS {
                    if let Some(shared) = OPTIONS.get() {
                        if let Err(error) = settings_window::open(hwnd, shared.clone()) {
                            message(&format!("Cannot open settings: {error}"));
                        }
                    }
                } else if command.0 as u32 == ABOUT {
                    message(&format!(
                        "ThaiFlip v{}\n\nผู้พัฒนา: {}\nสัญญาอนุญาต: {}\n\nแก้คำลืมเปลี่ยนภาษาอัตโนมัติ (ไทย ⇄ อังกฤษ) แบบออฟไลน์",
                        env!("CARGO_PKG_VERSION"),
                        env!("CARGO_PKG_AUTHORS"),
                        env!("CARGO_PKG_LICENSE")
                    ));
                } else if let Some(name) = (command.0 as u32)
                    .checked_sub(REMOVE_EXCLUSION)
                    .and_then(|i| exclusions.get(i as usize))
                {
                    set_exclusion(name, false);
                } else if command.0 as u32 == EXIT {
                    PostQuitMessage(0);
                }
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                let _ = DestroyMenu(menu);
                if GetForegroundWindow() == hwnd && !previous_foreground.0.is_null() {
                    let _ = SetForegroundWindow(previous_foreground);
                }
            }
            return LRESULT(0);
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

pub fn run() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let is_relaunch = std::env::args().any(|a| a == "--relaunch-admin");
        let is_background = std::env::args().any(|a| a == "--minimized" || a == "--startup");
        if is_relaunch {
            // Allow previous non-elevated instance a moment to release its mutex
            for _ in 0..25 {
                let test_mutex = CreateMutexW(None, false, w!("Local\\TabThai-0.1"));
                if let Ok(m) = test_mutex {
                    if GetLastError() != ERROR_ALREADY_EXISTS {
                        let _ = CloseHandle(m);
                        break;
                    }
                    let _ = CloseHandle(m);
                }
                thread::sleep(Duration::from_millis(60));
            }
        }
        let Ok(mutex) = CreateMutexW(None, false, w!("Local\\TabThai-0.1")) else {
            message("Cannot create application lock.");
            return;
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Bring up Settings window of the running instance instead of showing an error popup!
            if let Ok(existing) = FindWindowW(w!("ThaiFlipHiddenWindow"), w!("ThaiFlip")) {
                if !existing.0.is_null() {
                    let _ = PostMessageW(
                        Some(existing),
                        OPEN_SETTINGS_EXTERNAL,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            let _ = CloseHandle(mutex);
            return;
        }
        let settings = std::env::current_exe()
            .and_then(|path| Exclusions::load(path.with_file_name("excluded-apps.txt")));
        match settings {
            Ok(settings) => {
                let _ = SETTINGS.set(Mutex::new(settings));
            }
            Err(error) => {
                message(&format!(
                    "Cannot read excluded-apps.txt. Fix it and restart ThaiFlip.\n{error}"
                ));
                let _ = CloseHandle(mutex);
                return;
            }
        }
        let ini_exists = std::env::current_exe()
            .map(|p| p.with_file_name("settings.ini").exists())
            .unwrap_or(false);
        let preferences = std::env::current_exe()
            .and_then(|p| Preferences::load(p.with_file_name("settings.ini")));
        match preferences {
            Ok(preferences) => {
                AUTO_ENABLED.store(preferences.auto, Ordering::Relaxed);
                AUTO_LIVE_ENABLED.store(preferences.auto_live, Ordering::Relaxed);
                SHOW_HINTS.store(preferences.show_hints, Ordering::Relaxed);
                HINT_DURATION_MS.store(
                    u64::from(preferences.hint_seconds) * 1000,
                    Ordering::Relaxed,
                );
                let _ = OPTIONS.set(Arc::new(Mutex::new(Runtime::new(preferences))));
            }
            Err(error) => {
                message(&format!(
                    "Cannot read settings.ini. Fix it and restart.\n{error}"
                ));
                let _ = CloseHandle(mutex);
                return;
            }
        }

        let _ = LAST_FAST_UNDO.set(Mutex::new(None));
        let _ = HISTORY.set(Mutex::new(VecDeque::with_capacity(32)));
        refresh_os_layouts_if_changed();

        // Dedicated ultra-low-latency FIFO injector thread for Live & Space/Enter Auto-Switch
        let (fast_tx, fast_rx) = mpsc::channel::<FastTask>();
        let _ = FAST_JOBS.set(fast_tx);
        thread::spawn(move || {
            while !WORKERS_STOP.load(Ordering::Relaxed) {
                match fast_rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(FastTask::Auto {
                        action,
                        foreground,
                        focus,
                        before_hkl,
                        epoch,
                    }) => {
                        let fg_hwnd = HWND(foreground as *mut _);
                        let (bs, text_to_type) = if uses_grapheme_backspace(fg_hwnd) {
                            let text = if action.grapheme_prefix.is_empty() {
                                action.replacement.clone()
                            } else {
                                format!("{}{}", action.grapheme_prefix, action.replacement)
                            };
                            (action.grapheme_backspaces, text)
                        } else {
                            (action.backspaces, action.replacement.clone())
                        };
                        let inputs = build_backspace_and_unicode(bs, &text_to_type);
                        if send(&inputs) {
                            if let Some(layout) =
                                target_layout_preferred(action.target, action.target_hkl)
                            {
                                request_layout_switch(fg_hwnd, focus, layout);
                            }
                            if action.emit_enter {
                                thread::sleep(Duration::from_millis(15));
                                let enter_inputs = [
                                    key(VK_RETURN, KEYBD_EVENT_FLAGS(0), 0),
                                    key(VK_RETURN, KEYEVENTF_KEYUP, 0),
                                ];
                                let _ = send(&enter_inputs);
                            }
                            if !action.emit_enter {
                                if let Some(slot) = LAST_FAST_UNDO.get() {
                                    if let Ok(mut g) = slot.lock() {
                                        *g = Some(FastUndo {
                                            before: action.original.clone(),
                                            after: action.replacement.clone(),
                                            before_hkl,
                                            foreground,
                                            focus,
                                            stamp: UndoStamp {
                                                epoch,
                                                deadline: Instant::now() + Duration::from_secs(10),
                                            },
                                        });
                                    }
                                }
                            }
                            let mode_label = match action.kind {
                                AutoKind::Live => "อัตโนมัติ (ระหว่างพิมพ์)",
                                AutoKind::Space => "อัตโนมัติ (Space)",
                                AutoKind::Enter => "อัตโนมัติ (Enter)",
                            };
                            push_history(mode_label, &action.original, &action.replacement);
                        }
                    }
                    Ok(FastTask::RemapChar(ch)) => {
                        let mut buf = [0u16; 2];
                        let encoded = ch.encode_utf16(&mut buf);
                        let inputs: Vec<_> = encoded
                            .iter()
                            .flat_map(|&u| {
                                [
                                    key(VIRTUAL_KEY(0), KEYEVENTF_UNICODE, u),
                                    key(VIRTUAL_KEY(0), KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, u),
                                ]
                            })
                            .collect();
                        let _ = send(&inputs);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        let (tx, rx) = mpsc::channel::<ActionRequest>();
        let (hint_tx, hint_rx) = mpsc::sync_channel(1);
        let _ = HINTS.set(Mutex::new(hint_rx));
        let (ready_tx, ready_rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let automation: windows::core::Result<IUIAutomation> = if initialized {
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            } else {
                Err(windows::core::Error::from_hresult(E_FAIL))
            };
            let _ = ready_tx.send(automation.is_ok());
            if let Ok(automation) = automation {
                let mut undo = None;
                while !WORKERS_STOP.load(Ordering::Relaxed) {
                    match rx.recv_timeout(Duration::from_millis(120)) {
                        Ok(request) => {
                            let foreground = HWND(request.foreground as *mut _);
                            if GetForegroundWindow() != foreground {
                                continue;
                            }
                            let _ = handle_action(&automation, request, &mut undo);
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if undo.as_ref().is_some_and(|u| {
                                !u.stamp
                                    .valid(EDIT_EPOCH.load(Ordering::Relaxed), Instant::now())
                                    || u.foreground != GetForegroundWindow().0 as isize
                            }) {
                                undo = None;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                drop(automation);
            }
            if initialized {
                CoUninitialize();
            }
        });
        if ready_rx.recv() != Ok(true) {
            message("Windows Accessibility is unavailable.");
            let _ = worker.join();
            let _ = CloseHandle(mutex);
            return;
        }
        let (auto_tx, auto_rx) = mpsc::channel::<ActionRequest>();
        let correction_tx = tx.clone();
        thread::spawn(move || {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() {
                if let Ok(automation) =
                    CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                {
                    let detector = Detector::new();
                    while !WORKERS_STOP.load(Ordering::Relaxed) {
                        match auto_rx.recv_timeout(Duration::from_millis(120)) {
                            Ok(request) => {
                                if let Some(approved) =
                                    approve_auto(&automation, &detector, request)
                                {
                                    let _ = correction_tx.send(approved);
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                }
                CoUninitialize();
            }
        });
        let _ = AUTO_JOBS.set(auto_tx);

        thread::spawn(move || {
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if initialized {
                if let Ok(automation) =
                    CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                {
                    let detector = Detector::new();
                    while !WORKERS_STOP.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(120));
                        let revision = REVISION.load(Ordering::Relaxed);
                        let hint = inspect_word(&automation, &detector);
                        if REVISION.load(Ordering::Relaxed) == revision {
                            let _ = hint_tx.try_send(hint);
                        }
                    }
                }
                CoUninitialize();
            }
        });
        let _ = JOBS.set(tx);
        let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), windows::core::PCWSTR(1usize as *const u16))
                .unwrap_or_default(),
            lpszClassName: w!("ThaiFlipHiddenWindow"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            w!("ThaiFlip"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        ) else {
            message("Cannot create tray window.");
            return;
        };
        MAIN_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
        let mut tray = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: class.hIcon,
            ..Default::default()
        };
        let tip = wide("ThaiFlip: เปิดใช้งานอยู่ (คลิกเพื่อตั้งค่า / ทดสอบ)");
        tray.szTip[..tip.len()].copy_from_slice(&tip);
        if !Shell_NotifyIconW(NIM_ADD, &tray).as_bool() {
            message("Cannot add system tray icon.");
            return;
        }
        let overlay = Overlay::new(instance, hwnd, class.hIcon);
        if let Ok(overlay) = overlay {
            OVERLAY.with_borrow_mut(|slot| *slot = Some(overlay));
        }
        update_foreground_policy();
        if SetTimer(Some(hwnd), 1, 100, None) == 0 {
            message("Cannot start the foreground application timer.");
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray);
            let _ = DestroyWindow(hwnd);
            let _ = CloseHandle(mutex);
            return;
        }
        let mouse_handle =
            SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), Some(instance.into()), 0);
        TRACK_MOUSE.store(mouse_handle.is_ok(), Ordering::Relaxed);
        if mouse_handle.is_err() {
            SHOW_HINTS.store(false, Ordering::Relaxed);
        }

        // Open the Control Panel automatically on first run or explicit Admin relaunch (unless started via Windows Startup)
        if (!ini_exists || is_relaunch) && !is_background {
            if let Some(shared) = OPTIONS.get() {
                let _ = settings_window::open(hwnd, shared.clone());
            }
        }

        let hook_handle = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(instance.into()), 0);
        if let Ok(hook_handle) = hook_handle {
            let mut msg = MSG::default();
            loop {
                let status = GetMessageW(&mut msg, None, 0, 0).0;
                if status <= 0 {
                    break;
                }
                if !settings_window::dialog_message(&msg) {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let _ = UnhookWindowsHookEx(hook_handle);
        } else {
            message("Cannot register keyboard hook.");
        }
        let _ = Shell_NotifyIconW(NIM_DELETE, &tray);
        WORKERS_STOP.store(true, Ordering::Relaxed);
        if let Ok(mouse_handle) = mouse_handle {
            let _ = UnhookWindowsHookEx(mouse_handle);
        }
        let _ = KillTimer(Some(hwnd), 1);
        settings_window::close();
        OVERLAY.with_borrow_mut(|overlay| *overlay = None);
        MAIN_HWND.store(0, Ordering::Relaxed);
        let _ = DestroyWindow(hwnd);
        let _ = CloseHandle(mutex);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn auto_requires_same_approved_text_while_manual_bypasses_dictionary() {
        let mut request = super::ActionRequest {
            foreground: 0,
            focus: 0,
            epoch: 1,
            automatic: true,
            approved_text: None,
        };
        assert!(!request.permits_text("c]h; "));
        request.approved_text = Some("c]h; ".into());
        assert!(request.permits_text("c]h; "));
        assert!(!request.permits_text("hello "));
        request.automatic = false;
        assert!(request.permits_text("unknownname"));
    }

    #[test]
    fn hints_wait_for_typing_pause_and_expire() {
        assert!(!super::hint_time_active(0, 1000, 1000));
        assert!(!super::hint_time_active(100, 449, 1000));
        assert!(super::hint_time_active(100, 450, 1000));
        assert!(super::hint_time_active(100, 1099, 1000));
        assert!(!super::hint_time_active(100, 1100, 1000));
        assert!(!super::hint_time_active(1100, 1100, 1000));
    }

    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn menu_mask_uses_no_application_shortcut_and_precedes_alt_release() {
        for release_alt in [false, true] {
            let inputs = menu_mask_inputs(release_alt);
            assert_eq!(inputs.len(), if release_alt { 3 } else { 2 });
            unsafe {
                assert_eq!(inputs[0].Anonymous.ki.wVk, VIRTUAL_KEY(0xE8));
                assert_eq!(inputs[0].Anonymous.ki.dwFlags, KEYBD_EVENT_FLAGS(0));
                assert_eq!(inputs[1].Anonymous.ki.wVk, VIRTUAL_KEY(0xE8));
                assert_eq!(inputs[1].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
                if release_alt {
                    assert_eq!(inputs[2].Anonymous.ki.wVk, VK_LMENU);
                    assert_eq!(inputs[2].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
                }
                for input in inputs {
                    assert_eq!(input.Anonymous.ki.dwExtraInfo, OWN_INPUT);
                    assert_ne!(input.Anonymous.ki.wVk, VK_F24);
                }
            }
        }
    }

    #[test]
    fn undo_expires_and_rejects_intervening_input() {
        let now = Instant::now();
        let stamp = UndoStamp {
            epoch: 7,
            deadline: now + Duration::from_secs(10),
        };
        assert!(stamp.valid(7, now));
        assert!(!stamp.valid(8, now));
        assert!(!stamp.valid(7, now + Duration::from_secs(10)));
    }

    #[test]
    fn hkl_primary_language_matching_supports_all_english_and_thai_variants() {
        assert_eq!(
            hkl_to_target(HKL(0x041e041eusize as *mut _)),
            Some(Target::Thai)
        );
        assert_eq!(
            hkl_to_target(HKL(0xf020041eusize as *mut _)),
            Some(Target::Thai)
        );
        assert_eq!(
            hkl_to_target(HKL(0x04090409usize as *mut _)),
            Some(Target::English)
        );
        assert_eq!(
            hkl_to_target(HKL(0x08090809usize as *mut _)),
            Some(Target::English)
        ); // en-GB
    }

    unsafe fn pump() {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    #[test]
    fn native_selection_and_sensitive_field_guards() {
        unsafe {
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!("prefix c]h;"),
                WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                200,
                40,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            SendMessageW(edit, 0x00B1, Some(WPARAM(11)), Some(LPARAM(11)));
            assert_eq!(
                crate::caret::native_snapshot(edit),
                Some(("prefix c]h;".encode_utf16().collect(), 11))
            );
            SendMessageW(edit, 0x00B1, Some(WPARAM(0)), Some(LPARAM(11)));
            assert_eq!(crate::caret::native_snapshot(edit), None);
            let _ = DestroyWindow(edit);
            for style in [ES_PASSWORD, ES_READONLY] {
                let edit = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    w!("c]h;"),
                    WINDOW_STYLE(style as u32),
                    0,
                    0,
                    200,
                    40,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                assert_eq!(crate::caret::native_word(edit), None);
                let _ = DestroyWindow(edit);
            }
        }
    }

    #[test]
    #[ignore = "requires interactive Windows desktop with US and Thai Kedmanee installed"]
    fn desktop_replacement_and_guards() {
        unsafe {
            TRACK_MOUSE.store(true, Ordering::Relaxed);
            let original = GetKeyboardLayout(0);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("ThaiFlip integration test"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                50,
                50,
                500,
                200,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let deadline = Instant::now() + Duration::from_secs(45);
            while GetForegroundWindow() != hwnd && Instant::now() < deadline {
                pump();
                thread::sleep(Duration::from_millis(10));
            }
            if GetForegroundWindow() != hwnd {
                let _ = DestroyWindow(hwnd);
                panic!("Interactive desktop unavailable: the test window could not receive focus");
            }
            let _ = SETTINGS.set(Mutex::new(
                Exclusions::load(
                    std::env::temp_dir()
                        .join(format!("thaiflip-empty-test-{}.txt", std::process::id())),
                )
                .unwrap(),
            ));
            let (tx, rx) = mpsc::channel::<(isize, bool)>();
            let (done_tx, done_rx) = mpsc::channel();
            let worker = thread::spawn(move || {
                CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
                let automation: IUIAutomation =
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
                let mut undo = None;
                for (hwnd, reset) in rx {
                    if reset {
                        undo = None;
                    }
                    let request = ActionRequest {
                        foreground: hwnd,
                        focus: input_focus(HWND(hwnd as *mut _)),
                        epoch: EDIT_EPOCH.load(Ordering::Relaxed),
                        automatic: false,
                        approved_text: None,
                    };
                    let result =
                        handle_action(&automation, request, &mut undo).map_err(|e| e.to_string());
                    done_tx.send(result).unwrap();
                }
                drop(automation);
                CoUninitialize();
            });
            let cases = [
                ("prefix c]h;", 0, false, "prefix แล้ว", true),
            ("Hello ทั ืฟทำ รห", 0, false, "Hello my name is", true),
                ("แล้ว", 0, false, "c]h;", true),
                ("hello", 0, false, "้ำสสน", true),
                ("้ำสสน", 0, false, "hello", true),
                ("c]h;", ES_PASSWORD as u32, false, "c]h;", false),
                ("c]h;", ES_READONLY as u32, false, "c]h;", false),
                ("c]h;", 0, true, "แล้ว", true), // Selected text now converts cleanly!
                ("123", 0, false, "123", false),
                ("ไทยabc", 0, false, "ไทยabc", false),
                ("", 0, false, "", false),
            ];
            let mut failures = Vec::new();
            for (text, flags, select_all, expected, changed) in cases {
                let case_layout = GetKeyboardLayout(0);
                let text_w = wide(text);
                let edit = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    windows::core::PCWSTR(text_w.as_ptr()),
                    WS_CHILD
                        | WS_VISIBLE
                        | WS_TABSTOP
                        | WINDOW_STYLE(ES_MULTILINE as u32 | ES_AUTOHSCROLL as u32 | flags),
                    10,
                    10,
                    450,
                    80,
                    Some(hwnd),
                    None,
                    None,
                    None,
                )
                .unwrap();
                let _ = SetForegroundWindow(hwnd);
                let _ = SetFocus(Some(edit));
                let end = text.encode_utf16().count();
                SendMessageW(
                    edit,
                    0x00B1,
                    Some(WPARAM(if select_all { 0 } else { end })),
                    Some(LPARAM(end as isize)),
                );
                pump();
                tx.send((hwnd.0 as isize, true)).unwrap();
                let deadline = Instant::now() + Duration::from_secs(10);
                let result = loop {
                    pump();
                    if let Ok(result) = done_rx.try_recv() {
                        break result;
                    }
                    if Instant::now() > deadline {
                        panic!("Accessibility provider did not respond");
                    }
                    thread::sleep(Duration::from_millis(5));
                };
                let deadline = Instant::now() + Duration::from_millis(100);
                while Instant::now() < deadline {
                    pump();
                    thread::sleep(Duration::from_millis(2));
                }
                let mut buffer = vec![0u16; 512];
                let length = GetWindowTextW(edit, &mut buffer);
                let actual = String::from_utf16_lossy(&buffer[..length as usize]);
                if result != Ok(changed) || actual != expected {
                    failures.push(format!("{text:?}, style={flags}, selected={select_all}: {result:?}, actual={actual:?}, expected={expected:?}"));
                }
                if changed && !select_all {
                    tx.send((hwnd.0 as isize, false)).unwrap();
                    let deadline = Instant::now() + Duration::from_secs(10);
                    loop {
                        pump();
                        if let Ok(result) = done_rx.try_recv() {
                            if result != Ok(true) {
                                failures.push(format!("Undo was not handled: {result:?}"));
                            }
                            break;
                        }
                        if Instant::now() > deadline {
                            panic!("Undo did not respond");
                        }
                        thread::sleep(Duration::from_millis(5));
                    }
                    let deadline = Instant::now() + Duration::from_millis(100);
                    while Instant::now() < deadline {
                        pump();
                        thread::sleep(Duration::from_millis(2));
                    }
                    let length = GetWindowTextW(edit, &mut buffer);
                    if String::from_utf16_lossy(&buffer[..length as usize]) != text {
                        failures.push("Undo did not restore the exact original text".into());
                    }
                    let _ = ActivateKeyboardLayout(case_layout, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0));
                }
                let _ = DestroyWindow(edit);
            }
            drop(tx);
            worker.join().unwrap();
            let _ = ActivateKeyboardLayout(original, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0));
            let _ = DestroyWindow(hwnd);
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        }
    }
}

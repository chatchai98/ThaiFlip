use crate::{
    convert::ThaiLayout,
    input::{CaptureMode, Shortcut},
    preferences::{Preferences, Runtime},
    startup::{Registration, Value},
};
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicIsize, Ordering},
        Arc, Mutex,
    },
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::BST_CHECKED, HiDpi::*, WindowsAndMessaging::*},
    },
};

pub const SETTINGS_CHANGED: u32 = WM_APP + 10;
pub const PAUSE_TOGGLED_MSG: u32 = WM_APP + 12;
const CAPTURED: u32 = WM_APP + 11;
const HISTORY_UPDATED: u32 = WM_APP + 13;
const PAUSE_SYNC: u32 = WM_APP + 14;

const ENABLED_CHK: usize = 1000;
const MODE: usize = 1001;
const RECORD: usize = 1002;
const HINT_DURATION: usize = 1003;
const AUTO_SPACE_CHK: usize = 1004;
const AUTO_LIVE_CHK: usize = 1005;
const SHOW_HINTS_CHK: usize = 1006;
const STARTUP_CHK: usize = 1007;
const PRESET_SHIFT_BS: usize = 1008;
const CLEAR_HISTORY: usize = 1009;
const ELEVATE_BTN: usize = 1010;
const TEST_BOX: usize = 1011;
const TIP_LABEL_ID: usize = 1012;
const THAI_LAYOUT_COMBO: usize = 1013;
const MANAGE_EXCLUSIONS_BTN: usize = 1014;
const STATS_LABEL_ID: usize = 1015;
const FOOTER_STATUS_ID: usize = 1016;
const SAVE: usize = 1;
const CANCEL: usize = 2;

// ThaiFlip Brand Palette (from assets/thaiflip.svg)
const COL_NAVY: COLORREF = COLORREF(0x00432C15); // #152C43 Deep Ocean Navy
const COL_MINT: COLORREF = COLORREF(0x00D1E564); // #64E5D1 Mint Teal Accent
const COL_TEAL_DARK: COLORREF = COLORREF(0x006B7C0E); // #0E7C6B Deep Teal Text
const COL_CANVAS: COLORREF = COLORREF(0x00FBFAF4); // #F4FAFB Ice-Mist Background
const COL_CARD: COLORREF = COLORREF(0x00FFFFFF); // #FFFFFF Crisp White Card
const COL_BORDER: COLORREF = COLORREF(0x00ECE2D5); // #D5E2EC Subtle Card Border
const COL_TEXT: COLORREF = COLORREF(0x00332416); // #162433 Slate Ink
const COL_MUTED: COLORREF = COLORREF(0x007C6A58); // #586A7C Muted Slate
const COL_PILL_ACTIVE: COLORREF = COLORREF(0x004C5E18); // Dark Emerald Pill Fill
const COL_PILL_PAUSED: COLORREF = COLORREF(0x00224766); // Warm Amber Pill Fill

const MODES: [CaptureMode; 3] = [CaptureMode::Double, CaptureMode::Chord, CaptureMode::Single];
static WINDOW: AtomicIsize = AtomicIsize::new(0);
thread_local! { static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) }; }

struct Panel {
    owner: HWND,
    hwnd: HWND,
    icon: HICON,
    enabled_chk: HWND,
    auto: HWND,
    auto_live: HWND,
    thai_layout: HWND,
    show_hints: HWND,
    startup: HWND,
    hint_duration: HWND,
    exclusions_lbl: HWND,
    exclusions_btn: HWND,
    registration: Registration,
    startup_snapshot: Option<Value>,
    startup_available: bool,
    mode: HWND,
    shortcut: HWND,
    tip_label: HWND,
    stats_lbl: HWND,
    history_box: HWND,
    status: HWND,
    font: HFONT,
    small_font: HFONT,
    bold_font: HFONT,
    title_font: HFONT,
    card_brush: HBRUSH,
    canvas_brush: HBRUSH,
    draft: Shortcut,
    initial_preferences: Preferences,
    initial_paused: bool,
    committed: bool,
    shared: Arc<Mutex<Runtime>>,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

unsafe fn text(hwnd: HWND, value: &str) {
    let value = wide(value);
    let _ = SetWindowTextW(hwnd, PCWSTR(value.as_ptr()));
}

unsafe fn send(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> LRESULT {
    SendMessageW(hwnd, msg, Some(WPARAM(wp)), Some(LPARAM(lp)))
}

pub unsafe fn notify_capture() {
    let hwnd = WINDOW.load(Ordering::Relaxed);
    if hwnd != 0 {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), CAPTURED, WPARAM(0), LPARAM(0));
    }
}

pub unsafe fn notify_history() {
    let hwnd = WINDOW.load(Ordering::Relaxed);
    if hwnd != 0 {
        let _ = PostMessageW(
            Some(HWND(hwnd as *mut _)),
            HISTORY_UPDATED,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

pub unsafe fn notify_pause_changed() {
    let hwnd = WINDOW.load(Ordering::Relaxed);
    if hwnd != 0 {
        let _ = PostMessageW(
            Some(HWND(hwnd as *mut _)),
            PAUSE_SYNC,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

pub unsafe fn dialog_message(msg: &MSG) -> bool {
    let hwnd = WINDOW.load(Ordering::Relaxed);
    if hwnd == 0 {
        return false;
    }
    if msg.message == WM_KEYDOWN && matches!(msg.wParam.0 as u16, 13 | 32) {
        let ctrl_id = GetDlgCtrlID(msg.hwnd);
        if ctrl_id == TEST_BOX as i32 {
            return false;
        }
    }
    IsDialogMessageW(HWND(hwnd as *mut _), msg).as_bool()
}

unsafe fn format_history_text() -> String {
    let entries = crate::app::recent_history();
    if entries.is_empty() {
        "ยังไม่มีรายการในรอบนี้\r\nลองพิมพ์ในสนามทดลองด้านบน เช่น l;ylfu, mflv[, mogmuh, t;ut,m หรือ ะำหะ".into()
    } else {
        entries.join("\r\n")
    }
}

unsafe fn format_stats_text() -> String {
    format!("แปลงแล้ว {} ครั้ง", crate::app::conversion_count())
}

unsafe fn format_exclusions_text() -> String {
    format!("แอปที่ยกเว้น: {} รายการ", crate::app::excluded_apps_count())
}

unsafe fn update_tip_text(panel: &Panel) {
    let msg = format!(
        "กด {} เพื่อแปลงคำ/ข้อความที่คลุมดำ หรือกดซ้ำเพื่อย้อนกลับ (ระบบจะจำคำที่ย้อนกลับไม่แปลงซ้ำเอง)",
        panel.draft.label()
    );
    text(panel.tip_label, &msg);
}

unsafe fn apply_live_preview(panel: &Panel) {
    let is_enabled = send(panel.enabled_chk, BM_GETCHECK, 0, 0).0 == BST_CHECKED.0 as isize;
    if crate::app::is_paused() == is_enabled {
        crate::app::set_paused(!is_enabled);
    }
    if let Ok(mut runtime) = panel.shared.lock() {
        runtime.preferences.auto = send(panel.auto, BM_GETCHECK, 0, 0).0 == BST_CHECKED.0 as isize;
        runtime.preferences.auto_live =
            send(panel.auto_live, BM_GETCHECK, 0, 0).0 == BST_CHECKED.0 as isize;
        runtime.preferences.show_hints =
            send(panel.show_hints, BM_GETCHECK, 0, 0).0 == BST_CHECKED.0 as isize;
        let sel = send(panel.hint_duration, CB_GETCURSEL, 0, 0).0 as usize;
        if let Some(&sec) = Preferences::HINT_DURATIONS.get(sel) {
            runtime.preferences.hint_seconds = sec;
        }
        let lay_sel = send(panel.thai_layout, CB_GETCURSEL, 0, 0).0 as usize;
        if let Some(&lay) = ThaiLayout::ALL.get(lay_sel) {
            runtime.preferences.thai_layout = lay;
            runtime.keys.set_layout_mode(lay);
        }
        let mode_sel = MODES.get(send(panel.mode, CB_GETCURSEL, 0, 0).0 as usize);
        if mode_sel == Some(&panel.draft.capture_mode()) {
            runtime.preferences.shortcut = panel.draft;
            runtime.keys.configure(panel.draft);
        }
        let auto = runtime.preferences.auto;
        let auto_live = runtime.preferences.auto_live;
        runtime.keys.set_auto_modes(auto, auto_live);
    }
    crate::app::sync_preferences_to_atomics();
    let _ = InvalidateRect(Some(panel.hwnd), None, false);
    if !panel.owner.0.is_null() {
        let _ = PostMessageW(Some(panel.owner), SETTINGS_CHANGED, WPARAM(0), LPARAM(0));
    }
}

pub unsafe fn open(owner: HWND, shared: Arc<Mutex<Runtime>>) -> windows::core::Result<()> {
    let existing = WINDOW.load(Ordering::Relaxed);
    if existing != 0 {
        let hwnd = HWND(existing as *mut _);
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(hwnd);
        return Ok(());
    }
    let registration = Registration::current().map_err(|e| {
        windows::core::Error::new(E_FAIL, format!("Cannot read Windows Startup: {e}"))
    })?;
    open_with_startup(owner, shared, registration)
}

unsafe fn open_with_startup(
    owner: HWND,
    shared: Arc<Mutex<Runtime>>,
    registration: Registration,
) -> windows::core::Result<()> {
    let (startup_snapshot, startup_error) = match registration.read() {
        Ok(value) => (value, None),
        Err(error) => (None, Some(error.to_string())),
    };
    let startup_available = startup_error.is_none();
    let preferences = shared.lock().unwrap().preferences.clone();
    let initial_paused = crate::app::is_paused();
    let instance: HINSTANCE = GetModuleHandleW(None)?.into();
    let icon = LoadIconW(Some(instance), PCWSTR(1usize as *const u16))?;
    let canvas_brush = CreateSolidBrush(COL_CANVAS);
    let card_brush = CreateSolidBrush(COL_CARD);

    let class = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        lpszClassName: w!("ThaiFlipDashboard"),
        hbrBackground: canvas_brush,
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        hIcon: icon,
        ..Default::default()
    };
    RegisterClassW(&class);
    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_OVERLAPPED;
    let hwnd = CreateWindowExW(
        WS_EX_CONTROLPARENT,
        class.lpszClassName,
        w!("ThaiFlip — แผงควบคุมการสลับภาษาอัจฉริยะ"),
        style,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        780,
        560,
        Some(owner),
        None,
        Some(instance),
        None,
    )?;

    let result = (|| -> windows::core::Result<Panel> {
        let dpi = GetDpiForWindow(hwnd).max(96);
        let scale = |n: i32| (n as i64 * dpi as i64 / 96) as i32;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: scale(760),
            bottom: scale(518),
        };
        AdjustWindowRectExForDpi(&mut rect, style, false, WS_EX_CONTROLPARENT, dpi)?;
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?;

        let make_font = |px: i32, weight: i32| {
            CreateFontW(
                -scale(px),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                DEFAULT_PITCH.0 as u32,
                w!("Segoe UI"),
            )
        };
        let font = make_font(13, 400);
        let small_font = make_font(12, 400);
        let bold_font = make_font(13, 600);
        let title_font = make_font(20, 700);

        let child = |class: PCWSTR,
                     label: PCWSTR,
                     cstyle: WINDOW_STYLE,
                     id: usize,
                     x,
                     y,
                     width,
                     height|
         -> windows::core::Result<HWND> {
            let control = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                label,
                WS_CHILD | WS_VISIBLE | cstyle,
                scale(x),
                scale(y),
                scale(width),
                scale(height),
                Some(hwnd),
                Some(HMENU(id as *mut _)),
                Some(instance),
                None,
            )?;
            send(control, WM_SETFONT, font.0 as usize, 1);
            Ok(control)
        };

        if !crate::app::is_elevated() {
            child(
                w!("BUTTON"),
                w!("โหมด Admin ↗"),
                WS_TABSTOP,
                ELEVATE_BTN,
                636,
                21,
                108,
                28,
            )?;
        }

        // === LEFT COLUMN ===
        // Card 1: Smart Auto-Switch (x=16..382, y=84..228)
        let enabled_chk = child(
            w!("BUTTON"),
            w!("เปิดการทำงาน ThaiFlip (พัก/เปิดด่วน: Ctrl + CapsLock)"),
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            ENABLED_CHK,
            32,
            116,
            336,
            22,
        )?;
        send(
            enabled_chk,
            BM_SETCHECK,
            if !initial_paused {
                BST_CHECKED.0 as usize
            } else {
                0
            },
            0,
        );

        let auto_live = child(
            w!("BUTTON"),
            w!("แปลงทันทีระหว่างพิมพ์ (ประโยคไทยยาวไม่เว้นวรรค)"),
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            AUTO_LIVE_CHK,
            32,
            142,
            336,
            22,
        )?;
        send(
            auto_live,
            BM_SETCHECK,
            if preferences.auto_live {
                BST_CHECKED.0 as usize
            } else {
                0
            },
            0,
        );

        let auto = child(
            w!("BUTTON"),
            w!("แปลงเมื่อจบคำด้วย Space หรือ Enter"),
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            AUTO_SPACE_CHK,
            32,
            168,
            336,
            22,
        )?;
        send(
            auto,
            BM_SETCHECK,
            if preferences.auto {
                BST_CHECKED.0 as usize
            } else {
                0
            },
            0,
        );

        child(
            w!("STATIC"),
            w!("ผังแป้นไทย:"),
            WINDOW_STYLE(0),
            25,
            32,
            198,
            78,
            20,
        )?;
        let thai_layout = child(
            w!("COMBOBOX"),
            w!(""),
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            THAI_LAYOUT_COMBO,
            114,
            194,
            252,
            180,
        )?;
        for item in ThaiLayout::ALL {
            let label = wide(item.label());
            send(thai_layout, CB_ADDSTRING, 0, label.as_ptr() as isize);
        }
        send(
            thai_layout,
            CB_SETCURSEL,
            ThaiLayout::ALL
                .iter()
                .position(|l| *l == preferences.thai_layout)
                .unwrap_or(0),
            0,
        );

        // Card 2: Manual Shortcut & Caret Pill (x=16..382, y=240..368)
        child(
            w!("STATIC"),
            w!("โหมดปุ่ม:"),
            WINDOW_STYLE(0),
            11,
            32,
            274,
            60,
            20,
        )?;
        let mode = child(
            w!("COMBOBOX"),
            w!(""),
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            MODE,
            96,
            270,
            174,
            180,
        )?;
        for label in [
            w!("แตะปุ่มเดิม 2 ครั้ง"),
            w!("กดปุ่มร่วมกัน (Chord)"),
            w!("แตะปุ่มเดียว 1 ครั้ง"),
        ] {
            send(mode, CB_ADDSTRING, 0, label.0 as isize);
        }
        send(
            mode,
            CB_SETCURSEL,
            MODES
                .iter()
                .position(|m| *m == preferences.shortcut.capture_mode())
                .unwrap(),
            0,
        );

        child(
            w!("BUTTON"),
            w!("Shift+BS"),
            WS_TABSTOP,
            PRESET_SHIFT_BS,
            278,
            269,
            88,
            26,
        )?;

        child(
            w!("STATIC"),
            w!("คีย์ลัด:"),
            WINDOW_STYLE(0),
            12,
            32,
            306,
            60,
            20,
        )?;
        let shortcut = child(
            w!("EDIT"),
            w!(""),
            WS_BORDER | WS_TABSTOP | WINDOW_STYLE(ES_READONLY as u32 | ES_AUTOHSCROLL as u32),
            13,
            96,
            303,
            132,
            24,
        )?;
        text(shortcut, &preferences.shortcut.label());

        child(
            w!("BUTTON"),
            w!("ตั้งปุ่มใหม่..."),
            WS_TABSTOP,
            RECORD,
            236,
            302,
            130,
            26,
        )?;

        let show_hints = child(
            w!("BUTTON"),
            w!("ป้ายภาษาข้างเคอร์เซอร์"),
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            SHOW_HINTS_CHK,
            32,
            336,
            172,
            22,
        )?;
        send(
            show_hints,
            BM_SETCHECK,
            if preferences.show_hints {
                BST_CHECKED.0 as usize
            } else {
                0
            },
            0,
        );

        child(
            w!("STATIC"),
            w!("แสดง:"),
            WINDOW_STYLE(0),
            16,
            212,
            338,
            40,
            20,
        )?;
        let hint_duration = child(
            w!("COMBOBOX"),
            w!(""),
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            HINT_DURATION,
            254,
            334,
            112,
            180,
        )?;
        for seconds in Preferences::HINT_DURATIONS {
            let label = wide(&format!("{seconds} วินาที"));
            send(hint_duration, CB_ADDSTRING, 0, label.as_ptr() as isize);
        }
        send(
            hint_duration,
            CB_SETCURSEL,
            Preferences::HINT_DURATIONS
                .iter()
                .position(|s| *s == preferences.hint_seconds)
                .unwrap_or(2),
            0,
        );

        // Card 3: System & Excluded Apps (x=16..382, y=380..464)
        let startup = child(
            w!("BUTTON"),
            w!("เปิดอัตโนมัติเมื่อเข้าสู่ Windows"),
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            STARTUP_CHK,
            32,
            408,
            334,
            22,
        )?;
        send(
            startup,
            BM_SETCHECK,
            if registration.is_enabled(&startup_snapshot) {
                BST_CHECKED.0 as usize
            } else {
                0
            },
            0,
        );
        if !startup_available {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(startup, false);
        }

        let excl_str = format_exclusions_text();
        let excl_w = wide(&excl_str);
        let exclusions_lbl = child(
            w!("STATIC"),
            PCWSTR(excl_w.as_ptr()),
            WINDOW_STYLE(0),
            27,
            32,
            436,
            182,
            20,
        )?;
        let exclusions_btn = child(
            w!("BUTTON"),
            w!("จัดการแอปยกเว้น ▾"),
            WS_TABSTOP,
            MANAGE_EXCLUSIONS_BTN,
            222,
            432,
            144,
            25,
        )?;

        // === RIGHT COLUMN ===
        // Card 4: Live Playground (x=396..744, y=84..202)
        let sub_hint = child(
            w!("STATIC"),
            w!("ลองพิมพ์ผิดแป้น เช่น l;ylfu, mflv[, mogmuh, t;ut,m หรือ ะำหะ:"),
            WINDOW_STYLE(0),
            22,
            412,
            116,
            316,
            20,
        )?;
        send(sub_hint, WM_SETFONT, small_font.0 as usize, 1);

        let test_edit = child(
            w!("EDIT"),
            w!(""),
            WS_BORDER | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            TEST_BOX,
            412,
            142,
            316,
            36,
        )?;
        send(test_edit, WM_SETFONT, bold_font.0 as usize, 1);

        // Card 5: Activity Feed & Smart Undo Memory (x=396..744, y=214..464)
        let stats_str = format_stats_text();
        let stats_w = wide(&stats_str);
        let stats_lbl = child(
            w!("STATIC"),
            PCWSTR(stats_w.as_ptr()),
            WINDOW_STYLE(0x0002),
            STATS_LABEL_ID,
            580,
            226,
            148,
            20,
        )?;
        send(stats_lbl, WM_SETFONT, bold_font.0 as usize, 1);

        let history_box = child(
            w!("EDIT"),
            w!(""),
            WS_BORDER
                | WS_VSCROLL
                | WINDOW_STYLE(
                    ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32,
                ),
            24,
            412,
            252,
            316,
            132,
        )?;
        send(history_box, WM_SETFONT, small_font.0 as usize, 1);
        let hist_text = format_history_text();
        text(history_box, &hist_text);

        child(
            w!("BUTTON"),
            w!("ล้างประวัติ & คำที่จำไว้"),
            WS_TABSTOP,
            CLEAR_HISTORY,
            412,
            390,
            162,
            25,
        )?;

        let tip_label = child(
            w!("STATIC"),
            w!(""),
            WINDOW_STYLE(0),
            TIP_LABEL_ID,
            412,
            420,
            316,
            36,
        )?;
        send(tip_label, WM_SETFONT, small_font.0 as usize, 1);

        // === FOOTER BAR ===
        let status = child(
            w!("STATIC"),
            w!("พร้อมทำงาน — ทุกการปรับแต่งสามารถลองพิมพ์ทดสอบได้ทันที"),
            WINDOW_STYLE(0),
            FOOTER_STATUS_ID,
            18,
            480,
            492,
            26,
        )?;
        if let Some(error) = &startup_error {
            text(
                status,
                &format!("ไม่สามารถอ่านค่า Windows Startup ได้ ({error})"),
            );
        }

        child(
            w!("BUTTON"),
            w!("บันทึกถาวร"),
            WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
            SAVE,
            524,
            476,
            106,
            30,
        )?;
        child(
            w!("BUTTON"),
            w!("ปิดหน้าต่าง"),
            WS_TABSTOP,
            CANCEL,
            638,
            476,
            106,
            30,
        )?;

        let panel = Panel {
            owner,
            hwnd,
            icon,
            enabled_chk,
            auto,
            auto_live,
            thai_layout,
            show_hints,
            startup,
            hint_duration,
            exclusions_lbl,
            exclusions_btn,
            registration,
            startup_snapshot,
            startup_available,
            mode,
            shortcut,
            tip_label,
            stats_lbl,
            history_box,
            status,
            font,
            small_font,
            bold_font,
            title_font,
            card_brush,
            canvas_brush,
            draft: preferences.shortcut,
            initial_preferences: preferences,
            initial_paused,
            committed: false,
            shared: shared.clone(),
        };
        update_tip_text(&panel);
        Ok(panel)
    })();

    match result {
        Ok(panel) => {
            PANEL.with_borrow_mut(|p| *p = Some(panel));
            WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
            #[cfg(not(test))]
            {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
            }
            Ok(())
        }
        Err(e) => {
            let _ = DestroyWindow(hwnd);
            let _ = DeleteObject(card_brush.into());
            let _ = DeleteObject(canvas_brush.into());
            Err(e)
        }
    }
}

fn save_changes(
    previous: &Preferences,
    next: &Preferences,
    registration: &Registration,
    snapshot: &Option<Value>,
    enabled: bool,
) -> Result<(), String> {
    let change = if enabled != registration.is_enabled(snapshot) {
        registration.set_enabled(enabled, snapshot).map_err(|e| {
            format!("Windows Startup was not saved. Other settings were not changed.\n{e}")
        })?
    } else {
        None
    };
    let startup_changed = change.is_some();
    if previous != next {
        if let Err(error) = next.save() {
            if let Some(change) = change {
                if let Err(rollback) = registration.rollback(change) {
                    return Err(format!("Settings were not saved, and Windows Startup could not be restored. Reopen Settings to check Startup.\nSave: {error}\nRestore: {rollback}"));
                }
            }
            return Err(format!(
                "Settings were not saved. {}\n{error}",
                if startup_changed {
                    "Windows Startup was restored."
                } else {
                    ""
                }
            ));
        }
    }
    Ok(())
}

pub unsafe fn close() {
    WINDOW.store(0, Ordering::Relaxed);
    let panel = PANEL.with_borrow_mut(Option::take);
    if let Some(panel) = panel {
        if !panel.committed {
            if crate::app::is_paused() != panel.initial_paused {
                crate::app::set_paused(panel.initial_paused);
            }
            if let Ok(mut runtime) = panel.shared.lock() {
                runtime.keys.cancel_capture();
                runtime.keys.configure(panel.initial_preferences.shortcut);
                runtime.keys.set_auto_modes(
                    panel.initial_preferences.auto,
                    panel.initial_preferences.auto_live,
                );
                runtime
                    .keys
                    .set_layout_mode(panel.initial_preferences.thai_layout);
                runtime.preferences = panel.initial_preferences.clone();
            }
            crate::app::sync_preferences_to_atomics();
            if !panel.owner.0.is_null() {
                let _ = PostMessageW(Some(panel.owner), SETTINGS_CHANGED, WPARAM(0), LPARAM(0));
            }
        } else if let Ok(mut runtime) = panel.shared.lock() {
            runtime.keys.cancel_capture();
        }
        let _ = DestroyWindow(panel.hwnd);
        let _ = DeleteObject(panel.font.into());
        let _ = DeleteObject(panel.small_font.into());
        let _ = DeleteObject(panel.bold_font.into());
        let _ = DeleteObject(panel.title_font.into());
        let _ = DeleteObject(panel.card_brush.into());
        let _ = DeleteObject(panel.canvas_brush.into());
    }
}

unsafe fn draw_card(
    dc: HDC,
    scale: &dyn Fn(i32) -> i32,
    title_font: HFONT,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    heading: &str,
) {
    let pen = CreatePen(PS_SOLID, scale(1).max(1), COL_BORDER);
    let fill = CreateSolidBrush(COL_CARD);
    let old_pen = SelectObject(dc, pen.into());
    let old_brush = SelectObject(dc, fill.into());
    let _ = RoundRect(
        dc,
        scale(x1),
        scale(y1),
        scale(x2),
        scale(y2),
        scale(12),
        scale(12),
    );
    SelectObject(dc, old_pen);
    SelectObject(dc, old_brush);
    let _ = DeleteObject(pen.into());
    let _ = DeleteObject(fill.into());

    // Mint-Teal vertical accent bar next to card heading
    let bar = RECT {
        left: scale(x1 + 14),
        top: scale(y1 + 12),
        right: scale(x1 + 18),
        bottom: scale(y1 + 28),
    };
    let bar_brush = CreateSolidBrush(COL_TEAL_DARK);
    FillRect(dc, &bar, bar_brush);
    let _ = DeleteObject(bar_brush.into());

    let old_f = SelectObject(dc, title_font.into());
    SetTextColor(dc, COL_NAVY);
    let mut h_wide = wide(heading);
    let h_len = h_wide.len() - 1;
    let mut h_rc = RECT {
        left: scale(x1 + 25),
        top: scale(y1 + 10),
        right: scale(x2 - 14),
        bottom: scale(y1 + 30),
    };
    DrawTextW(
        dc,
        &mut h_wide[..h_len],
        &mut h_rc,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    SelectObject(dc, old_f);
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_CLOSE {
        close();
        return LRESULT(0);
    }
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let dpi = GetDpiForWindow(hwnd).max(96);
        let scale = |n: i32| (n as i64 * dpi as i64 / 96) as i32;
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);

        // Canvas background
        let canvas = CreateSolidBrush(COL_CANVAS);
        FillRect(dc, &client, canvas);
        let _ = DeleteObject(canvas.into());

        // Deep Ocean Navy Hero Header
        let header = RECT {
            left: 0,
            top: 0,
            right: client.right,
            bottom: scale(68),
        };
        let navy = CreateSolidBrush(COL_NAVY);
        FillRect(dc, &header, navy);
        let _ = DeleteObject(navy.into());

        // Mint-Teal 3px bottom accent stripe on header
        let stripe = RECT {
            left: 0,
            top: scale(68),
            right: client.right,
            bottom: scale(71),
        };
        let mint = CreateSolidBrush(COL_MINT);
        FillRect(dc, &stripe, mint);
        let _ = DeleteObject(mint.into());

        SetBkMode(dc, TRANSPARENT);
        PANEL.with_borrow(|p| {
            if let Some(panel) = p {
                let _ = DrawIconEx(
                    dc,
                    scale(18),
                    scale(14),
                    panel.icon,
                    scale(40),
                    scale(40),
                    0,
                    None,
                    DI_NORMAL,
                );

                let old_font = SelectObject(dc, panel.title_font.into());
                SetTextColor(dc, COLORREF(0x00FFFFFF));
                let mut title = wide(&format!("ThaiFlip  v{}", env!("CARGO_PKG_VERSION")));
                let tlen = title.len() - 1;
                let mut title_rc = RECT {
                    left: scale(68),
                    top: scale(10),
                    right: scale(480),
                    bottom: scale(36),
                };
                DrawTextW(
                    dc,
                    &mut title[..tlen],
                    &mut title_rc,
                    DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );

                SelectObject(dc, panel.font.into());
                SetTextColor(dc, COL_MINT);
                let admin_tag = if crate::app::is_elevated() {
                    " • โหมด Admin"
                } else {
                    ""
                };
                let sub_str = format!(
                    "ตรวจจับแป้นอัตโนมัติ: {}{admin_tag}",
                    crate::app::detected_layouts_summary()
                );
                let mut sub = wide(&sub_str);
                let slen = sub.len() - 1;
                let mut sub_rc = RECT {
                    left: scale(68),
                    top: scale(37),
                    right: scale(510),
                    bottom: scale(59),
                };
                DrawTextW(
                    dc,
                    &mut sub[..slen],
                    &mut sub_rc,
                    DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                );

                // Live Status Pill in Header
                let paused = crate::app::is_paused();
                let pill_right = if crate::app::is_elevated() { 742 } else { 624 };
                let pill_left = pill_right - 110;
                let pill_pen = CreatePen(PS_SOLID, scale(1).max(1), COL_MINT);
                let pill_fill = CreateSolidBrush(if paused {
                    COL_PILL_PAUSED
                } else {
                    COL_PILL_ACTIVE
                });
                let op = SelectObject(dc, pill_pen.into());
                let ob = SelectObject(dc, pill_fill.into());
                let _ = RoundRect(
                    dc,
                    scale(pill_left),
                    scale(21),
                    scale(pill_right),
                    scale(49),
                    scale(14),
                    scale(14),
                );
                SelectObject(dc, op);
                SelectObject(dc, ob);
                let _ = DeleteObject(pill_pen.into());
                let _ = DeleteObject(pill_fill.into());

                SelectObject(dc, panel.bold_font.into());
                SetTextColor(dc, COLORREF(0x00FFFFFF));
                let mut pill_txt = wide(if paused {
                    "⏸ พักชั่วคราว"
                } else {
                    "● ทำงานอยู่"
                });
                let plen = pill_txt.len() - 1;
                let mut pill_rc = RECT {
                    left: scale(pill_left),
                    top: scale(21),
                    right: scale(pill_right),
                    bottom: scale(49),
                };
                DrawTextW(
                    dc,
                    &mut pill_txt[..plen],
                    &mut pill_rc,
                    DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
                );
                SelectObject(dc, old_font);

                // Five Crisp Rounded Cards (Two-Column Layout)
                draw_card(
                    dc,
                    &scale,
                    panel.bold_font,
                    16,
                    84,
                    382,
                    228,
                    "โหมดสลับภาษาอัจฉริยะ (Auto-Switch)",
                );
                draw_card(
                    dc,
                    &scale,
                    panel.bold_font,
                    16,
                    240,
                    382,
                    368,
                    "คีย์ลัดแปลงคำเอง & ป้ายข้างเคอร์เซอร์",
                );
                draw_card(
                    dc,
                    &scale,
                    panel.bold_font,
                    16,
                    380,
                    382,
                    464,
                    "ระบบและการยกเว้นรายโปรแกรม",
                );
                draw_card(
                    dc,
                    &scale,
                    panel.bold_font,
                    396,
                    84,
                    744,
                    202,
                    "สนามทดลองพิมพ์สด (Live Sandbox)",
                );
                draw_card(
                    dc,
                    &scale,
                    panel.bold_font,
                    396,
                    214,
                    744,
                    464,
                    "บันทึกกิจกรรมล่าสุด",
                );
            }
        });

        let _ = EndPaint(hwnd, &ps);
        return LRESULT(0);
    }
    if msg == WM_CTLCOLORSTATIC || msg == WM_CTLCOLORBTN {
        let hdc = HDC(wp.0 as _);
        let ctrl = HWND(lp.0 as _);
        let id = GetDlgCtrlID(ctrl) as usize;
        let mut brush = GetSysColorBrush(COLOR_WINDOW);
        PANEL.with_borrow(|p| {
            if let Some(panel) = p {
                if id == FOOTER_STATUS_ID {
                    SetTextColor(hdc, COL_MUTED);
                    SetBkColor(hdc, COL_CANVAS);
                    brush = panel.canvas_brush;
                } else {
                    if id == STATS_LABEL_ID {
                        SetTextColor(hdc, COL_TEAL_DARK);
                    } else if id == TIP_LABEL_ID {
                        SetTextColor(hdc, COL_MUTED);
                    } else {
                        SetTextColor(hdc, COL_TEXT);
                    }
                    SetBkColor(hdc, COL_CARD);
                    brush = panel.card_brush;
                }
            }
        });
        return LRESULT(brush.0 as isize);
    }
    if msg == WM_ACTIVATE && wp.0 & 0xffff == WA_INACTIVE as usize {
        PANEL.with_borrow(|p| {
            if let Some(p) = p {
                if let Ok(mut r) = p.shared.lock() {
                    r.keys.cancel_capture();
                }
            }
        });
    }
    if msg == HISTORY_UPDATED {
        PANEL.with_borrow(|panel| {
            if let Some(panel) = panel {
                let hist = format_history_text();
                text(panel.history_box, &hist);
                let stats = format_stats_text();
                text(panel.stats_lbl, &stats);
            }
        });
        return LRESULT(0);
    }
    if msg == PAUSE_SYNC {
        PANEL.with_borrow(|panel| {
            if let Some(panel) = panel {
                let checked = if !crate::app::is_paused() {
                    BST_CHECKED.0 as usize
                } else {
                    0
                };
                send(panel.enabled_chk, BM_SETCHECK, checked, 0);
                let _ = InvalidateRect(Some(panel.hwnd), None, false);
            }
        });
        return LRESULT(0);
    }
    if msg == CAPTURED {
        PANEL.with_borrow_mut(|panel| {
            if let Some(panel) = panel {
                let result = panel
                    .shared
                    .lock()
                    .ok()
                    .and_then(|mut r| r.keys.take_capture());
                match result {
                    Some(Ok(shortcut)) => {
                        panel.draft = shortcut;
                        text(panel.shortcut, &shortcut.label());
                        update_tip_text(panel);
                        apply_live_preview(panel);
                        text(
                            panel.status,
                            "ตั้งปุ่มลัดใหม่แล้ว ทดสอบในสนามทดลองได้ทันที หรือกด \"บันทึกถาวร\"",
                        );
                    }
                    Some(Err(reason)) => text(panel.status, reason),
                    None => {}
                }
            }
        });
        return LRESULT(0);
    }
    if msg == WM_COMMAND {
        let command = wp.0 & 0xffff;
        let notif = wp.0 >> 16;

        if matches!(
            command,
            ENABLED_CHK | AUTO_SPACE_CHK | AUTO_LIVE_CHK | SHOW_HINTS_CHK
        ) {
            PANEL.with_borrow(|panel| {
                if let Some(panel) = panel {
                    apply_live_preview(panel);
                }
            });
            return LRESULT(0);
        }

        if matches!(command, HINT_DURATION | THAI_LAYOUT_COMBO) && notif == CBN_SELCHANGE as usize {
            PANEL.with_borrow(|panel| {
                if let Some(panel) = panel {
                    apply_live_preview(panel);
                }
            });
            return LRESULT(0);
        }

        if command == MANAGE_EXCLUSIONS_BTN {
            let mut btn_rc = RECT::default();
            let (btn_hwnd, lbl_hwnd) = PANEL.with_borrow(|p| {
                p.as_ref()
                    .map(|p| (p.exclusions_btn, p.exclusions_lbl))
                    .unwrap_or_default()
            });
            if !btn_hwnd.0.is_null() && GetWindowRect(btn_hwnd, &mut btn_rc).is_ok() {
                crate::app::open_exclusions_popup(hwnd, btn_rc.left, btn_rc.bottom);
                let updated = format_exclusions_text();
                text(lbl_hwnd, &updated);
            }
            return LRESULT(0);
        }

        if command == CLEAR_HISTORY {
            crate::app::clear_history();
            PANEL.with_borrow(|panel| {
                if let Some(panel) = panel {
                    text(panel.status, "ล้างบันทึกกิจกรรมและรายการคำที่จำไว้เรียบร้อยแล้ว");
                }
            });
            return LRESULT(0);
        }

        if command == ELEVATE_BTN {
            let _ = crate::app::relaunch_as_admin(hwnd);
            return LRESULT(0);
        }

        if command == PRESET_SHIFT_BS {
            PANEL.with_borrow_mut(|panel| {
                if let Some(panel) = panel {
                    if let Ok(mut runtime) = panel.shared.lock() {
                        runtime.keys.cancel_capture();
                    }
                    panel.draft = Shortcut::SHIFT_BACKSPACE;
                    send(panel.mode, CB_SETCURSEL, 1, 0);
                    text(panel.shortcut, &panel.draft.label());
                    update_tip_text(panel);
                    apply_live_preview(panel);
                    text(
                        panel.status,
                        "สลับคีย์ลัดเป็น Shift+Backspace แล้ว ลองทดสอบได้ทันที หรือกด \"บันทึกถาวร\"",
                    );
                }
            });
            return LRESULT(0);
        }

        if command == MODE && notif == CBN_SELCHANGE as usize {
            PANEL.with_borrow_mut(|panel| {
                if let Some(panel) = panel {
                    if let Ok(mut runtime) = panel.shared.lock() {
                        runtime.keys.cancel_capture();
                    }
                    let selected = MODES.get(send(panel.mode, CB_GETCURSEL, 0, 0).0 as usize);
                    panel.draft = match (selected, panel.draft) {
                        (
                            Some(CaptureMode::Single),
                            Shortcut::Single(key) | Shortcut::Double(key),
                        ) => Shortcut::Single(key),
                        (
                            Some(CaptureMode::Double),
                            Shortcut::Single(key) | Shortcut::Double(key),
                        ) => Shortcut::Double(key),
                        _ => panel.draft,
                    };
                    text(panel.shortcut, &panel.draft.label());
                    update_tip_text(panel);
                    apply_live_preview(panel);
                    text(
                        panel.status,
                        if selected == Some(&panel.draft.capture_mode()) {
                            "กด \"บันทึกถาวร\" เพื่อเก็บโหมดคีย์ลัดนี้"
                        } else {
                            "กดปุ่ม \"ตั้งปุ่มใหม่...\" เพื่อเลือกปุ่มสำหรับโหมดนี้"
                        },
                    );
                }
            });
            return LRESULT(0);
        }

        if !matches!(command, RECORD | SAVE | CANCEL) {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        if command == CANCEL {
            close();
            return LRESULT(0);
        }
        let mut saved_owner = None;
        let mut save_error = None;
        PANEL.with_borrow_mut(|panel| {
            let Some(panel) = panel else {
                return;
            };
            if command == RECORD {
                let Some(&mode) = MODES.get(send(panel.mode, CB_GETCURSEL, 0, 0).0 as usize) else {
                    return;
                };
                if let Ok(mut runtime) = panel.shared.lock() {
                    runtime.keys.begin_capture(mode);
                }
                text(
                    panel.status,
                    if mode != CaptureMode::Chord {
                        "แตะปุ่ม Alt ซ้าย หรือ Ctrl/Shift ที่ต้องการ 1 ครั้ง (กด Esc เพื่อยกเลิก)"
                    } else {
                        "กดชุดปุ่มที่ต้องการ เช่น Shift+Backspace หรือ Ctrl+Space (กด Esc เพื่อยกเลิก)"
                    },
                );
            } else if command == SAVE {
                let selected = MODES.get(send(panel.mode, CB_GETCURSEL, 0, 0).0 as usize);
                if selected != Some(&panel.draft.capture_mode()) {
                    text(
                        panel.status,
                        "กรุณากด \"ตั้งปุ่มใหม่...\" ให้ตรงกับโหมดปุ่มที่เลือกก่อนบันทึก",
                    );
                    return;
                }
                let mut preferences = panel.initial_preferences.clone();
                preferences.auto = send(panel.auto, BM_GETCHECK, 0, 0).0 == BST_CHECKED.0 as isize;
                preferences.auto_live =
                    send(panel.auto_live, BM_GETCHECK, 0, 0).0 == BST_CHECKED.0 as isize;
                preferences.show_hints =
                    send(panel.show_hints, BM_GETCHECK, 0, 0).0 == BST_CHECKED.0 as isize;
                let lay_sel = send(panel.thai_layout, CB_GETCURSEL, 0, 0).0 as usize;
                preferences.thai_layout =
                    ThaiLayout::ALL.get(lay_sel).copied().unwrap_or_default();
                preferences.shortcut = panel.draft;
                let selected = send(panel.hint_duration, CB_GETCURSEL, 0, 0).0 as usize;
                let Some(seconds) = Preferences::HINT_DURATIONS.get(selected) else {
                    text(panel.status, "กรุณาเลือกเวลาแสดงป้ายที่ถูกต้อง");
                    return;
                };
                preferences.hint_seconds = *seconds;
                let startup_enabled = panel.startup_available
                    && send(panel.startup, BM_GETCHECK, 0, 0).0 == BST_CHECKED.0 as isize;
                if let Err(error) = save_changes(
                    &panel.initial_preferences,
                    &preferences,
                    &panel.registration,
                    &panel.startup_snapshot,
                    startup_enabled,
                ) {
                    text(panel.status, "บันทึกไม่สำเร็จ กรุณาตรวจสอบข้อความแจ้งเตือน");
                    save_error = Some((panel.hwnd, error));
                    return;
                }
                let app_enabled =
                    send(panel.enabled_chk, BM_GETCHECK, 0, 0).0 == BST_CHECKED.0 as isize;
                if crate::app::is_paused() == app_enabled {
                    crate::app::set_paused(!app_enabled);
                }
                if let Ok(mut runtime) = panel.shared.lock() {
                    runtime.keys.configure(preferences.shortcut);
                    runtime
                        .keys
                        .set_auto_modes(preferences.auto, preferences.auto_live);
                    runtime.keys.set_layout_mode(preferences.thai_layout);
                    runtime.preferences = preferences;
                    panel.committed = true;
                    saved_owner = Some(panel.owner);
                }
            }
        });
        if let Some((_owner, _error)) = save_error {
            #[cfg(not(test))]
            {
                let error = wide(&_error);
                MessageBoxW(
                    Some(_owner),
                    PCWSTR(error.as_ptr()),
                    w!("ThaiFlip"),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
        if let Some(owner) = saved_owner {
            close();
            crate::app::sync_preferences_to_atomics();
            if !owner.0.is_null() {
                let _ = PostMessageW(Some(owner), SETTINGS_CHANGED, WPARAM(0), LPARAM(0));
            }
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{input::CTRL, preferences::Preferences};
    static UI_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn single_tap_selection_saves_and_reopens_without_rerecording() {
        let _guard = UI_TEST_LOCK.lock().unwrap();
        unsafe {
            let path = unique_path("single-tap-settings");
            let shared = Arc::new(Mutex::new(Runtime::new(
                Preferences::load(path.clone()).unwrap(),
            )));
            let registration = Registration::isolated().unwrap();
            open_with_startup(HWND::default(), shared.clone(), registration.clone()).unwrap();
            let (hwnd, mode) = PANEL.with_borrow(|p| {
                let p = p.as_ref().unwrap();
                (p.hwnd, p.mode)
            });
            send(mode, CB_SETCURSEL, 2, 0);
            send(hwnd, WM_COMMAND, MODE | ((CBN_SELCHANGE as usize) << 16), 0);
            send(hwnd, WM_COMMAND, SAVE, 0);
            assert_eq!(
                Preferences::load(path.clone()).unwrap().shortcut,
                Shortcut::Single(164)
            );
            assert_eq!(registration.read().unwrap(), None);
            open_with_startup(HWND::default(), shared, registration).unwrap();
            PANEL.with_borrow(|p| {
                let p = p.as_ref().unwrap();
                assert_eq!(send(p.mode, CB_GETCURSEL, 0, 0).0, 2);
                assert_eq!(p.draft, Shortcut::Single(164));
            });
            close();
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn settings_form_records_saves_and_reloads_without_changing_foreground() {
        let _guard = UI_TEST_LOCK.lock().unwrap();
        unsafe {
            let path = unique_path("settings-form");
            assert!(!path.exists());
            let shared = Arc::new(Mutex::new(Runtime::new(
                Preferences::load(path.clone()).unwrap(),
            )));
            let foreground = GetForegroundWindow();
            open(HWND::default(), shared.clone()).unwrap();
            assert_eq!(GetForegroundWindow(), foreground);
            let (hwnd, auto, auto_live, thai_layout, mode, shortcut, hint_duration) =
                PANEL.with_borrow(|p| {
                    let p = p.as_ref().unwrap();
                    (
                        p.hwnd,
                        p.auto,
                        p.auto_live,
                        p.thai_layout,
                        p.mode,
                        p.shortcut,
                        p.hint_duration,
                    )
                });
            send(mode, CB_SETCURSEL, 1, 0);
            send(thai_layout, CB_SETCURSEL, 3, 0); // Manoonchai
            {
                let mut runtime = shared.lock().unwrap();
                runtime.keys.begin_capture(CaptureMode::Chord);
                runtime.keys.event(162, true, 0, 1, true);
                runtime.keys.event(119, true, 1, 1, true);
                runtime.keys.event(119, false, 2, 1, true);
                runtime.keys.event(162, false, 3, 1, true);
            }
            send(hwnd, CAPTURED, 0, 0);
            let mut label = [0u16; 64];
            let count = GetWindowTextW(shortcut, &mut label);
            assert_eq!(
                String::from_utf16_lossy(&label[..count as usize]),
                "Ctrl+F8"
            );
            send(auto, BM_SETCHECK, BST_CHECKED.0 as usize, 0);
            send(auto_live, BM_SETCHECK, BST_CHECKED.0 as usize, 0);
            send(hint_duration, CB_SETCURSEL, 6, 0);
            send(hwnd, WM_COMMAND, SAVE, 0);
            assert_eq!(WINDOW.load(Ordering::Relaxed), 0);
            let saved = Preferences::load(path.clone()).unwrap();
            assert!(saved.auto);
            assert!(saved.auto_live);
            assert_eq!(saved.thai_layout, ThaiLayout::Manoonchai);
            assert_eq!(saved.hint_seconds, 30);
            assert_eq!(
                saved.shortcut,
                Shortcut::Chord {
                    modifiers: CTRL,
                    key: 119
                }
            );
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn shift_backspace_preset_button_and_cancel_rollback_work() {
        let _guard = UI_TEST_LOCK.lock().unwrap();
        unsafe {
            let path = unique_path("shift-bs-preset");
            let shared = Arc::new(Mutex::new(Runtime::new(
                Preferences::load(path.clone()).unwrap(),
            )));
            let registration = Registration::isolated().unwrap();
            open_with_startup(HWND::default(), shared.clone(), registration).unwrap();
            let hwnd = PANEL.with_borrow(|p| p.as_ref().unwrap().hwnd);

            send(hwnd, WM_COMMAND, PRESET_SHIFT_BS, 0);
            assert_eq!(
                shared.lock().unwrap().preferences.shortcut,
                Shortcut::SHIFT_BACKSPACE
            );

            send(hwnd, WM_COMMAND, CANCEL, 0);
            assert_eq!(
                shared.lock().unwrap().preferences.shortcut,
                Shortcut::Double(164)
            );
            assert!(!path.exists());
        }
    }

    #[test]
    fn startup_checkbox_saves_reloads_and_disables_from_real_registry_state() {
        let _guard = UI_TEST_LOCK.lock().unwrap();
        unsafe {
            let path = unique_path("startup-ui");
            assert!(!path.exists());
            let shared = Arc::new(Mutex::new(Runtime::new(
                Preferences::load(path.clone()).unwrap(),
            )));
            let registration = Registration::isolated().unwrap();
            let foreground = GetForegroundWindow();
            open_with_startup(HWND::default(), shared.clone(), registration.clone()).unwrap();
            let (hwnd, startup) = PANEL.with_borrow(|p| {
                let p = p.as_ref().unwrap();
                (p.hwnd, p.startup)
            });
            assert_eq!(send(startup, BM_GETCHECK, 0, 0).0, 0);
            send(startup, BM_SETCHECK, BST_CHECKED.0 as usize, 0);
            send(hwnd, WM_COMMAND, SAVE, 0);
            if WINDOW.load(Ordering::Relaxed) != 0 {
                close();
                return;
            }
            assert!(registration.is_enabled(&registration.read().unwrap()));
            assert!(!path.exists());
            open_with_startup(HWND::default(), shared, registration.clone()).unwrap();
            let (hwnd, startup) = PANEL.with_borrow(|p| {
                let p = p.as_ref().unwrap();
                (p.hwnd, p.startup)
            });
            assert_eq!(send(startup, BM_GETCHECK, 0, 0).0, BST_CHECKED.0 as isize);
            send(startup, BM_SETCHECK, 0, 0);
            send(hwnd, WM_COMMAND, SAVE, 0);
            assert_eq!(registration.read().unwrap(), None);
            assert_eq!(GetForegroundWindow(), foreground);
        }
    }

    #[test]
    fn unreadable_startup_does_not_block_other_settings() {
        let _guard = UI_TEST_LOCK.lock().unwrap();
        unsafe {
            let path = unique_path("unreadable-startup");
            let shared = Arc::new(Mutex::new(Runtime::new(
                Preferences::load(path.clone()).unwrap(),
            )));
            let Ok(registration) = Registration::unreadable_for_test() else {
                return;
            };
            open_with_startup(HWND::default(), shared, registration.clone()).unwrap();
            let (hwnd, startup, auto) = PANEL.with_borrow(|p| {
                let p = p.as_ref().unwrap();
                (p.hwnd, p.startup, p.auto)
            });
            assert!(
                !windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(startup).as_bool()
            );
            send(auto, BM_SETCHECK, 0, 0);
            send(hwnd, WM_COMMAND, SAVE, 0);
            assert_eq!(WINDOW.load(Ordering::Relaxed), 0);
            assert!(!Preferences::load(path.clone()).unwrap().auto);
            assert!(registration.read().is_err());
            std::fs::remove_file(path).unwrap();
        }
    }

    fn unique_path(label: &str) -> std::path::PathBuf {
        std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join(format!(
                "{label}-{}-{}.ini",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
    }

    #[test]
    fn failed_settings_save_rolls_startup_back_and_preserves_file() {
        let path = unique_path("startup-rollback");
        let previous = Preferences::load(path.clone()).unwrap();
        previous.save().unwrap();
        let original = std::fs::read(&path).unwrap();
        let temporary = path.with_extension(format!("txt.tmp-{}", std::process::id()));
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .unwrap();
        let registration = Registration::isolated().unwrap();
        let mut next = previous.clone();
        next.auto = !previous.auto;
        assert!(save_changes(&previous, &next, &registration, &None, true).is_err());
        assert_eq!(registration.read().unwrap(), None);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::remove_file(temporary).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn duration_only_change_is_persisted_without_changing_startup() {
        let path = unique_path("hint-duration");
        let previous = Preferences::load(path.clone()).unwrap();
        let mut next = previous.clone();
        next.hint_seconds = 5;
        let registration = Registration::isolated().unwrap();
        save_changes(&previous, &next, &registration, &None, false).unwrap();
        assert_eq!(Preferences::load(path.clone()).unwrap().hint_seconds, 5);
        assert_eq!(registration.read().unwrap(), None);
        std::fs::remove_file(path).unwrap();
    }
}

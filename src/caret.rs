use windows::{
    core::{Interface, BSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::ClientToScreen,
        System::{Ole::*, Variant::*},
        UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const MAX_WORD: usize = 512;
const EM_GETSEL_MSG: u32 = 0x00B0;
const EM_SETSEL_MSG: u32 = 0x00B1;
const EM_REPLACESEL_MSG: u32 = 0x00C2;
const EM_GETTEXTEX_MSG: u32 = 0x045E;
const EM_GETTEXTLENGTHEX_MSG: u32 = 0x045F;

#[repr(C)]
struct GetTextLengthEx {
    flags: u32,
    codepage: u32,
}

#[repr(C)]
struct GetTextEx {
    cb: u32,
    flags: u32,
    codepage: u32,
    lp_default_char: *const u8,
    lp_used_def_char: *mut i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadMode {
    Selected,
    Current,
    Completed,
}

pub unsafe fn native_message(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> Option<usize> {
    let mut result = 0;
    (SendMessageTimeoutW(
        hwnd,
        msg,
        WPARAM(wp),
        LPARAM(lp),
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        300,
        Some(&mut result),
    )
    .0 != 0)
        .then_some(result)
}

fn is_richedit_hwnd(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return false;
    }
    String::from_utf16_lossy(&buf[..len as usize])
        .to_ascii_lowercase()
        .starts_with("richedit")
}

pub unsafe fn native_selection_snapshot(hwnd: HWND) -> Option<(Vec<u16>, usize, usize)> {
    let mut sel_start: u32 = 0;
    let mut sel_end: u32 = 0;
    native_message(
        hwnd,
        EM_GETSEL_MSG,
        (&mut sel_start as *mut u32) as usize,
        (&mut sel_end as *mut u32) as isize,
    )?;
    let (start, end) = (sel_start as usize, sel_end as usize);
    if start > end {
        return None;
    }

    if is_richedit_hwnd(hwnd) {
        // Use EM_GETTEXTEX with GT_DEFAULT (0) and UTF-16 (1200) so CRLF counts as '\r' (1 unit),
        // matching RichEdit's EM_GETSEL and EM_SETSEL character indices on multi-line text!
        let gtl = GetTextLengthEx {
            flags: 0,
            codepage: 1200,
        };
        let length = native_message(
            hwnd,
            EM_GETTEXTLENGTHEX_MSG,
            (&gtl as *const GetTextLengthEx) as usize,
            0,
        )?;
        if length <= 65534 && end <= length {
            let mut text = vec![0u16; length + 2];
            let gte = GetTextEx {
                cb: (text.len() * 2) as u32,
                flags: 0,
                codepage: 1200,
                lp_default_char: std::ptr::null(),
                lp_used_def_char: std::ptr::null_mut(),
            };
            if let Some(copied) = native_message(
                hwnd,
                EM_GETTEXTEX_MSG,
                (&gte as *const GetTextEx) as usize,
                text.as_mut_ptr() as isize,
            ) {
                if copied <= length && end <= copied {
                    text.truncate(copied);
                    return Some((text, start, end));
                }
            }
        }
    }

    let length = native_message(hwnd, WM_GETTEXTLENGTH, 0, 0)?;
    if length > 65534 || end > length {
        return None;
    }
    let mut text = vec![0u16; length + 1];
    if native_message(hwnd, WM_GETTEXT, text.len(), text.as_mut_ptr() as isize)? != length {
        return None;
    }
    text.truncate(length);
    Some((text, start, end))
}

#[cfg(test)]
pub unsafe fn native_snapshot(hwnd: HWND) -> Option<(Vec<u16>, usize)> {
    let (text, start, end) = native_selection_snapshot(hwnd)?;
    (start == end).then_some((text, end))
}

#[cfg(test)]
pub unsafe fn native_word(hwnd: HWND) -> Option<(Vec<u16>, usize, String)> {
    native_word_mode(hwnd, ReadMode::Current).map(|(t, _, e, w)| (t, e, w))
}

fn token(prefix: &str, mode: ReadMode) -> Option<&str> {
    if mode == ReadMode::Selected {
        return (!prefix.trim().is_empty() && prefix.chars().count() <= MAX_WORD).then_some(prefix);
    }
    let before = if mode == ReadMode::Completed {
        prefix.strip_suffix(' ')?
    } else {
        prefix
    };
    let word = before.rsplit(char::is_whitespace).next()?;
    if word.is_empty() || word.chars().count() > MAX_WORD {
        return None;
    }
    let start = before.len() - word.len();
    // A Thai combining mark can belong to the preceding space's grapheme cluster.
    let start = if before[..start].ends_with(' ') {
        start - 1
    } else {
        start
    };
    Some(&prefix[start..])
}

fn native_editor(class: &str) -> bool {
    let class = class.to_ascii_lowercase();
    class == "edit" || class.starts_with("richedit")
}

unsafe fn replace_native_selection(hwnd: HWND, replacement: &str) -> bool {
    if replacement.contains('\0') {
        return false;
    }
    let text: Vec<u16> = replacement.encode_utf16().chain(Some(0)).collect();
    // EM_REPLACESEL is marshalled by Windows and inserts the full UTF-16 span, including leading marks.
    native_message(hwnd, EM_REPLACESEL_MSG, 1, text.as_ptr() as isize).is_some()
}

unsafe fn native_word_mode(
    hwnd: HWND,
    mode: ReadMode,
) -> Option<(Vec<u16>, usize, usize, String)> {
    if GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & (ES_PASSWORD as u32 | ES_READONLY as u32) != 0 {
        return None;
    }
    let (text, sel_start, sel_end) = native_selection_snapshot(hwnd)?;
    if mode == ReadMode::Selected {
        if sel_start >= sel_end {
            return None;
        }
        let selected = String::from_utf16(&text[sel_start..sel_end]).ok()?;
        let word = token(&selected, ReadMode::Selected)?.to_owned();
        return Some((text, sel_start, sel_end, word));
    }
    if sel_start != sel_end {
        return None;
    }
    let prefix = String::from_utf16(&text[..sel_end]).ok()?;
    let word = token(&prefix, mode)?.to_owned();
    let word_u16 = word.encode_utf16().count();
    let start = sel_end.checked_sub(word_u16)?;
    Some((text, start, sel_end, word))
}

enum Selection {
    Native {
        hwnd: HWND,
        snapshot: Vec<u16>,
        start: usize,
        end: usize,
    },
    Accessible {
        pattern: IUIAutomationTextPattern,
        selected: IUIAutomationTextRange,
        range: IUIAutomationTextRange,
    },
}

pub struct Word {
    pub text: String,
    focused: IUIAutomationElement,
    selection: Selection,
    mode: ReadMode,
}

unsafe fn gui_focus(foreground: HWND) -> Option<GUITHREADINFO> {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if GetGUIThreadInfo(0, &mut info).is_ok() && !info.hwndFocus.0.is_null() {
        return Some(info);
    }
    GetGUIThreadInfo(GetWindowThreadProcessId(foreground, None), &mut info).ok()?;
    Some(info)
}

impl Word {
    pub unsafe fn replace_native(&self, replacement: &str) -> Option<bool> {
        match &self.selection {
            Selection::Native { hwnd, .. } => Some(replace_native_selection(*hwnd, replacement)),
            _ => None,
        }
    }

    pub unsafe fn matches_replacement(
        &self,
        automation: &IUIAutomation,
        after: &Word,
        replacement: &str,
    ) -> windows::core::Result<bool> {
        if after.text != replacement
            || !automation
                .CompareElements(&self.focused, &after.focused)?
                .as_bool()
        {
            return Ok(false);
        }
        match (&self.selection, &after.selection) {
            (
                Selection::Native {
                    hwnd,
                    snapshot,
                    start,
                    end,
                },
                Selection::Native {
                    hwnd: other,
                    snapshot: actual,
                    end: position,
                    ..
                },
            ) => Ok(hwnd == other
                && native_after(snapshot, *end, end.saturating_sub(*start), replacement)
                    .is_some_and(|(text, caret)| text == *actual && caret == *position)),
            (Selection::Accessible { range, .. }, Selection::Accessible { range: actual, .. }) => {
                Ok(range.CompareEndpoints(
                    TextPatternRangeEndpoint_Start,
                    actual,
                    TextPatternRangeEndpoint_Start,
                )? == 0)
            }
            _ => Ok(false),
        }
    }

    pub unsafe fn is_current(
        &self,
        automation: &IUIAutomation,
        foreground: HWND,
    ) -> windows::core::Result<bool> {
        if GetForegroundWindow() != foreground
            || self.focused.CurrentIsPassword()?.as_bool()
            || !automation
                .CompareElements(&self.focused, &automation.GetFocusedElement()?)?
                .as_bool()
        {
            return Ok(false);
        }
        match &self.selection {
            Selection::Native {
                hwnd,
                snapshot,
                start,
                end,
            } => {
                if gui_focus(foreground).is_none_or(|f| !f.hwndFocus.0.is_null() && f.hwndFocus != *hwnd) {
                    return Ok(false);
                }
                Ok(native_word_mode(*hwnd, self.mode).is_some_and(
                    |(text, s, e, word)| {
                        text == *snapshot && s == *start && e == *end && word == self.text
                    },
                ))
            }
            Selection::Accessible {
                pattern,
                selected,
                range,
            } => {
                let current = pattern.GetSelection()?;
                if current.Length()? != 1 {
                    return Ok(false);
                }
                let current = current.GetElement(0)?;
                Ok(selected.CompareEndpoints(
                    TextPatternRangeEndpoint_Start,
                    &current,
                    TextPatternRangeEndpoint_Start,
                )? == 0
                    && selected.CompareEndpoints(
                        TextPatternRangeEndpoint_End,
                        &current,
                        TextPatternRangeEndpoint_End,
                    )? == 0
                    && range.GetText(-1)?.to_string() == self.text)
            }
        }
    }

    pub unsafe fn select_if_unchanged(
        &self,
        automation: &IUIAutomation,
        foreground: HWND,
    ) -> windows::core::Result<bool> {
        // Allow VK_SHIFT (e.g., Shift+Backspace shortcut!), block only Ctrl/Alt/Win
        if !self.is_current(automation, foreground)?
            || [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
                .iter()
                .any(|k| GetAsyncKeyState(k.0 as i32) < 0)
        {
            return Ok(false);
        }
        match &self.selection {
            Selection::Native {
                hwnd, start, end, ..
            } => {
                if native_message(*hwnd, EM_SETSEL_MSG, *start, *end as isize).is_none() {
                    return Ok(false);
                }
                let mut actual_start: u32 = 0;
                let mut actual_end: u32 = 0;
                Ok(native_message(
                    *hwnd,
                    EM_GETSEL_MSG,
                    (&mut actual_start as *mut u32) as usize,
                    (&mut actual_end as *mut u32) as isize,
                )
                .is_some()
                    && actual_start as usize == *start
                    && actual_end as usize == *end)
            }
            Selection::Accessible { range, pattern, .. } => {
                range.Select()?;
                let actual = pattern.GetSelection()?;
                Ok(actual.Length()? == 1
                    && actual.GetElement(0)?.GetText(-1)?.to_string() == self.text)
            }
        }
    }

    pub unsafe fn position(&self, foreground: HWND) -> Option<POINT> {
        if let Some(info) = gui_focus(foreground) {
            if !info.hwndCaret.0.is_null() && info.rcCaret.bottom > info.rcCaret.top {
                let mut point = POINT {
                    x: info.rcCaret.right,
                    y: info.rcCaret.bottom,
                };
                if ClientToScreen(info.hwndCaret, &mut point).as_bool() {
                    return Some(point);
                }
            }
        }
        if let Selection::Accessible { selected, .. } = &self.selection {
            let range = selected.Clone().ok()?;
            if range
                .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)
                .ok()?
                == 0
            {
                return None;
            }
            return range_position(&range);
        }
        None
    }
}

fn native_after(
    snapshot: &[u16],
    caret: usize,
    before_length: usize,
    replacement: &str,
) -> Option<(Vec<u16>, usize)> {
    let start = caret.checked_sub(before_length)?;
    if caret > snapshot.len() {
        return None;
    }
    let mut after = snapshot[..start].to_vec();
    after.extend(replacement.encode_utf16());
    let position = after.len();
    after.extend_from_slice(&snapshot[caret..]);
    Some((after, position))
}

unsafe fn range_position(range: &IUIAutomationTextRange) -> Option<POINT> {
    let array = range.GetBoundingRectangles().ok()?;
    if array.is_null() {
        return None;
    }
    let result = (|| {
        if SafeArrayGetDim(array) != 1
            || SafeArrayGetElemsize(array) as usize != std::mem::size_of::<f64>()
        {
            return None;
        }
        let low = SafeArrayGetLBound(array, 1).ok()?;
        let high = SafeArrayGetUBound(array, 1).ok()?;
        let count = high.checked_sub(low)?.checked_add(1)?;
        if count < 4 || count % 4 != 0 {
            return None;
        }
        let mut rect = [0f64; 4];
        for (offset, value) in rect.iter_mut().enumerate() {
            let index = high - 3 + offset as i32;
            SafeArrayGetElement(array, &index, (value as *mut f64).cast()).ok()?;
        }
        if !rect.iter().all(|v| v.is_finite() && v.abs() < 1_000_000.0)
            || rect[2] < 0.0
            || rect[3] <= 0.0
        {
            return None;
        }
        Some(POINT {
            x: (rect[0] + rect[2]) as i32,
            y: (rect[1] + rect[3]) as i32,
        })
    })();
    let _ = SafeArrayDestroy(array);
    result
}

pub unsafe fn read_word(
    automation: &IUIAutomation,
    foreground: HWND,
) -> windows::core::Result<Option<Word>> {
    read_word_mode(automation, foreground, ReadMode::Current)
}

pub unsafe fn read_word_mode(
    automation: &IUIAutomation,
    foreground: HWND,
    mode: ReadMode,
) -> windows::core::Result<Option<Word>> {
    if foreground.0.is_null() || GetForegroundWindow() != foreground {
        return Ok(None);
    }
    let focused = automation.GetFocusedElement()?;
    if focused.CurrentIsPassword()?.as_bool() {
        return Ok(None);
    }
    let class = focused.CurrentClassName()?.to_string();
    if native_editor(&class) {
        let hwnd = focused.CurrentNativeWindowHandle()?;
        if !hwnd.0.is_null()
            && GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & (ES_PASSWORD as u32 | ES_READONLY as u32)
                != 0
        {
            return Ok(None);
        }
        if let Some((snapshot, start, end, text)) = native_word_mode(hwnd, mode) {
            return Ok(Some(Word {
                mode,
                text,
                focused,
                selection: Selection::Native {
                    hwnd,
                    snapshot,
                    start,
                    end,
                },
            }));
        }
        if class.eq_ignore_ascii_case("edit") {
            return Ok(None);
        }
    }
    let Ok(raw_pattern) = focused.GetCurrentPattern(UIA_TextPatternId) else {
        return Ok(None);
    };
    let pattern: IUIAutomationTextPattern = raw_pattern.cast()?;
    let selections = pattern.GetSelection()?;
    if selections.Length()? != 1 {
        return Ok(None);
    }
    let selected = selections.GetElement(0)?;
    // Only reject if provider explicitly reports VARIANT_TRUE for IsReadOnly (many apps return VT_UNKNOWN/NotSupported!)
    if let Ok(mut read_only) = selected.GetAttributeValue(UIA_IsReadOnlyAttributeId) {
        let explicitly_readonly = read_only.Anonymous.Anonymous.vt == VT_BOOL
            && read_only.Anonymous.Anonymous.Anonymous.boolVal == VARIANT_TRUE;
        let _ = VariantClear(&mut read_only);
        if explicitly_readonly {
            return Ok(None);
        }
    }

    if mode == ReadMode::Selected {
        let sel_text = selected.GetText((MAX_WORD * 2 + 4) as i32)?.to_string();
        if sel_text.trim().is_empty() || sel_text.chars().count() > MAX_WORD {
            return Ok(None);
        }
        let range = selected.Clone()?;
        return Ok(Some(Word {
            mode,
            text: sel_text,
            focused,
            selection: Selection::Accessible {
                pattern,
                selected,
                range,
            },
        }));
    }

    if !selected.GetText(1)?.is_empty() {
        return Ok(None);
    }
    let mut range = selected.Clone()?;
    let mut text = String::new();
    if mode == ReadMode::Completed {
        if range.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)? == 0 {
            return Ok(None);
        }
        text = range.GetText(-1)?.to_string();
        if text != " " {
            return Ok(None);
        }
    }
    for _ in 0..=MAX_WORD {
        if range.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)? == 0 {
            let prefix = pattern.DocumentRange()?.Clone()?;
            prefix.MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &selected,
                TextPatternRangeEndpoint_Start,
            )?;
            let limit = (MAX_WORD * 2 + 4) as i32;
            let full = prefix.GetText(limit)?.to_string();
            if full.encode_utf16().count() < limit as usize
                && token(&full, mode) == Some(full.as_str())
                && full.ends_with(&text)
            {
                range = prefix;
                text = full;
            }
            break;
        }
        let candidate = range.GetText(-1)?.to_string();
        if candidate.chars().next().is_some_and(char::is_whitespace) {
            let Some(span) = token(&candidate, mode) else {
                return Ok(None);
            };
            if span != candidate {
                range = range.FindText(&BSTR::from(span), true, false)?;
                if range.GetText(-1)?.to_string() != span {
                    return Ok(None);
                }
            }
            text = span.to_owned();
            break;
        }
        text = candidate;
        if text.chars().count() > MAX_WORD + usize::from(mode == ReadMode::Completed) {
            return Ok(None);
        }
    }
    if token(&text, mode) != Some(text.as_str()) {
        return Ok(None);
    }
    Ok(Some(Word {
        mode,
        text,
        focused,
        selection: Selection::Accessible {
            pattern,
            selected,
            range,
        },
    }))
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn native_completed_word_and_long_input_use_real_edit_selection() {
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                windows::core::w!("EDIT"),
                windows::core::w!("prefix c]h; "),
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
            native_message(hwnd, EM_SETSEL_MSG, 12, 12).unwrap();
            assert_eq!(
                native_word_mode(hwnd, ReadMode::Completed).unwrap().3,
                " c]h; "
            );
            assert!(native_word_mode(hwnd, ReadMode::Current).is_none());

            // Highlighted/selected text mode works on multi-word phrase
            native_message(hwnd, EM_SETSEL_MSG, 7, 11).unwrap();
            assert_eq!(
                native_word_mode(hwnd, ReadMode::Selected).unwrap().3,
                "c]h;"
            );

            let mut long: Vec<u16> = "ก".repeat(512).encode_utf16().chain(Some(0)).collect();
            SetWindowTextW(hwnd, windows::core::PCWSTR(long.as_ptr())).unwrap();
            native_message(hwnd, EM_SETSEL_MSG, 512, 512).unwrap();
            assert_eq!(
                native_word_mode(hwnd, ReadMode::Current)
                    .unwrap()
                    .3
                    .chars()
                    .count(),
                512
            );
            long.insert(0, 'ก' as u16);
            SetWindowTextW(hwnd, windows::core::PCWSTR(long.as_ptr())).unwrap();
            native_message(hwnd, EM_SETSEL_MSG, 513, 513).unwrap();
            assert!(native_word_mode(hwnd, ReadMode::Current).is_none());
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn multiline_richedit_and_selection_offsets_stay_exact() {
        unsafe {
            let library = windows::Win32::System::LibraryLoader::LoadLibraryW(windows::core::w!(
                "Msftedit.dll"
            ))
            .unwrap();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                windows::core::w!("RICHEDIT50W"),
                windows::core::w!(""),
                WINDOW_STYLE(ES_MULTILINE as u32 | ES_AUTOHSCROLL as u32),
                0,
                0,
                300,
                120,
                None,
                None,
                None,
                None,
            )
            .unwrap();

            // Multi-line text with CRLF: line 2 conversion must align 1-to-1 with RichEdit offsets!
            let multi = "บรรทัดแรก\r\nบรรทัดสอง\r\nc]h;";
            let text_w: Vec<u16> = multi.encode_utf16().chain(Some(0)).collect();
            SetWindowTextW(hwnd, windows::core::PCWSTR(text_w.as_ptr())).unwrap();
            // Move caret to end (-1 / large index)
            native_message(hwnd, EM_SETSEL_MSG, 1000, 1000).unwrap();
            let (_, start, end, word) = native_word_mode(hwnd, ReadMode::Current).unwrap();
            assert_eq!(word, "c]h;");
            native_message(hwnd, EM_SETSEL_MSG, start, end as isize).unwrap();
            assert!(replace_native_selection(hwnd, "แล้ว"));
            let (after_buf, _, _) = native_selection_snapshot(hwnd).unwrap();
            assert_eq!(
                String::from_utf16(&after_buf).unwrap(),
                "บรรทัดแรก\rบรรทัดสอง\rแล้ว"
            );

            let _ = DestroyWindow(hwnd);
            let _ = FreeLibrary(library);
        }
    }

    #[test]
    fn completed_words_keep_the_space_for_undo_and_long_words_are_bounded() {
        assert_eq!(token("prefix c]h; ", ReadMode::Completed), Some(" c]h; "));
        assert_eq!(token("hello  ", ReadMode::Completed), None);
        assert_eq!(token("hello\n", ReadMode::Completed), None);
        assert_eq!(token("hello ", ReadMode::Current), None);
        let long = "ก".repeat(512);
        assert_eq!(token(&long, ReadMode::Current), Some(long.as_str()));
        assert!(token(&format!("{long}ก"), ReadMode::Current).is_none());
    }

    #[test]
    fn undo_anchor_preserves_surrogates_and_text_after_caret() {
        let before: Vec<u16> = "😀 c]h; tail".encode_utf16().collect();
        let (after, caret) = native_after(&before, 7, 4, "แล้ว").unwrap();
        assert_eq!(String::from_utf16(&after).unwrap(), "😀 แล้ว tail");
        assert_eq!(caret, 7);
        assert_eq!(native_after(&before, 1, 4, "แล้ว"), None);
        assert_eq!(native_after(&before, 999, 4, "แล้ว"), None);
    }

    #[test]
    fn leading_marks_stay_with_the_space_cluster_in_both_read_modes() {
        assert_eq!(token("prefix ืนะรดั", ReadMode::Current), Some(" ืนะรดั"));
        assert_eq!(token("prefix ืนะรดั ", ReadMode::Completed), Some(" ืนะรดั "));
        assert_eq!(token("ืนะรดั", ReadMode::Current), Some("ืนะรดั"));
        assert_eq!(token("prefix\nืนะรดั", ReadMode::Current), Some("ืนะรดั"));
        assert!(native_editor("RichEditD2DPT"));
        assert!(native_editor("RICHEDIT50W"));
        assert!(!native_editor("Chrome_RenderWidgetHostHWND"));
    }

    #[test]
    fn real_richedit_preserves_notify_and_leading_thai_marks_when_replaced() {
        unsafe {
            let library = windows::Win32::System::LibraryLoader::LoadLibraryW(windows::core::w!(
                "Msftedit.dll"
            ))
            .unwrap();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                windows::core::w!("RICHEDIT50W"),
                windows::core::w!(""),
                WINDOW_STYLE(ES_MULTILINE as u32 | ES_AUTOHSCROLL as u32),
                0,
                0,
                300,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            for (before, expected) in [
                ("notify", "ืนะรดั"),
                ("ืนะรดั", "notify"),
                ("prefix notify", "prefix ืนะรดั"),
                ("prefix ืนะรดั", "prefix notify"),
                ("n", "ื"),
                ("ื", "n"),
                ("ิ", "b"),
            ] {
                let text: Vec<u16> = before.encode_utf16().chain(Some(0)).collect();
                SetWindowTextW(hwnd, windows::core::PCWSTR(text.as_ptr())).unwrap();
                let caret = before.encode_utf16().count();
                native_message(hwnd, EM_SETSEL_MSG, caret, caret as isize).unwrap();
                let (_, start, position, word) =
                    native_word_mode(hwnd, ReadMode::Current).unwrap();
                let replacement = crate::convert::convert(&word).unwrap().0;
                native_message(hwnd, EM_SETSEL_MSG, start, position as isize).unwrap();
                assert!(replace_native_selection(hwnd, &replacement));
                let (actual, _) = native_snapshot(hwnd).unwrap();
                assert_eq!(String::from_utf16(&actual).unwrap(), expected, "{before:?}");
            }
            let _ = DestroyWindow(hwnd);
            let _ = FreeLibrary(library);
        }
    }
}

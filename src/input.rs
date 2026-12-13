use crate::{
    convert::{map_char, LayoutTable, Target, ThaiLayout},
    detector::{detect_boundary_suffix_multi, detect_live_suffix_multi},
};

#[inline]
fn is_thai_char(c: char) -> bool {
    ('\u{0e00}'..='\u{0e7f}').contains(&c)
}

/// Returns true if `c` attaches to the preceding base character in a UAX #29
/// Extended Grapheme Cluster (Thai `Extend` combining marks + `U+0E33` SARA AM `SpacingMark`).
#[inline]
pub fn is_thai_grapheme_attach(c: char) -> bool {
    matches!(
        c,
        '\u{0E31}' | '\u{0E33}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}'
    )
}

/// Counts UAX #29 grapheme clusters for Thai/ASCII text (used by terminals/TUIs
/// where one `VK_BACK` deletes an entire base + combining-mark cluster).
pub fn grapheme_backspace_count(text: &str) -> usize {
    let mut count = 0;
    for (idx, ch) in text.chars().enumerate() {
        if idx == 0 || !is_thai_grapheme_attach(ch) {
            count += 1;
        }
    }
    count
}

fn trailing_grapheme_cluster(text: &str) -> &str {
    let mut last_start = 0;
    for (byte_idx, ch) in text.char_indices() {
        if !is_thai_grapheme_attach(ch) {
            last_start = byte_idx;
        }
    }
    &text[last_start..]
}

/// Computes `(grapheme_backspaces, prefix_to_reemit)` for grapheme-cluster-deleting
/// terminals/TUIs when deleting `on_screen_span` at the end of `full_on_screen`.
pub fn grapheme_deletion_plan(
    full_on_screen: &str,
    on_screen_span: &str,
    preceded_by_space: bool,
) -> (usize, String) {
    let bs = grapheme_backspace_count(on_screen_span);
    let starts_attach = on_screen_span
        .chars()
        .next()
        .is_some_and(is_thai_grapheme_attach);
    if !starts_attach {
        return (bs, String::new());
    }
    let prefix_len = full_on_screen.len().saturating_sub(on_screen_span.len());
    if prefix_len > 0 {
        let before = &full_on_screen[..prefix_len];
        return (bs, trailing_grapheme_cluster(before).to_owned());
    }
    if preceded_by_space {
        return (bs, " ".to_owned());
    }
    (bs, String::new())
}

pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const ALT: u8 = 4;
const WIN: u8 = 8;
const DOUBLE_MS: u64 = 400;
const PENDING_LAYOUT_MS: u64 = 350;

pub fn normalize_modifier(key: u16, scan: u32, extended: bool) -> u16 {
    match key {
        16 => {
            if scan == 0x36 {
                161
            } else {
                160
            }
        }
        17 => {
            if extended {
                163
            } else {
                162
            }
        }
        18 => {
            if extended {
                165
            } else {
                164
            }
        }
        _ => key,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Single(u16),
    Double(u16),
    Chord { modifiers: u8, key: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    Single,
    Double,
    Chord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoKind {
    Live,
    Space,
    Enter,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoAction {
    pub kind: AutoKind,
    pub original: String,
    pub replacement: String,
    pub backspaces: usize,
    pub grapheme_backspaces: usize,
    pub grapheme_prefix: String,
    pub target: Target,
    pub target_hkl: isize,
    pub layout_name: &'static str,
    pub emit_enter: bool,
}

pub fn modifier(vk: u16) -> u8 {
    match vk {
        16 | 160 | 161 => SHIFT,
        17 | 162 | 163 => CTRL,
        18 | 164 | 165 => ALT,
        91 | 92 => WIN,
        _ => 0,
    }
}

pub fn typing_key(vk: u16, modifiers: u8) -> bool {
    modifiers & (CTRL | ALT | WIN) == 0
        && matches!(vk, 8 | 32 | 46 | 48..=90 | 96..=111 | 186..=226 | 229)
}

fn key_name(vk: u16) -> Option<String> {
    Some(match vk {
        48..=57 | 65..=90 => char::from_u32(vk as u32)?.to_string(),
        112..=135 => format!("F{}", vk - 111),
        8 => "Backspace".into(),
        9 => "Tab".into(),
        13 => "Enter".into(),
        19 => "Pause".into(),
        20 => "CapsLock".into(),
        27 => "Escape".into(),
        32 => "Space".into(),
        33 => "PageUp".into(),
        34 => "PageDown".into(),
        35 => "End".into(),
        36 => "Home".into(),
        37 => "Left".into(),
        38 => "Up".into(),
        39 => "Right".into(),
        40 => "Down".into(),
        45 => "Insert".into(),
        46 => "Delete".into(),
        160 => "LShift".into(),
        161 => "RShift".into(),
        162 => "LCtrl".into(),
        163 => "RCtrl".into(),
        164 => "LAlt".into(),
        186 => ";".into(),
        187 => "=".into(),
        188 => ",".into(),
        189 => "-".into(),
        190 => ".".into(),
        191 => "/".into(),
        192 => "`".into(),
        219 => "[".into(),
        220 => "\\".into(),
        221 => "]".into(),
        222 => "'".into(),
        _ => return None,
    })
}

/// Deterministic fallback key translation for US / Thai Kedmanee when OS ToUnicodeEx is not used.
pub fn translate_vk(vk: u16, shift: bool, caps_lock: bool, layout: Target) -> Option<char> {
    let us = match vk {
        65..=90 => {
            let base = (vk as u8 - b'A' + b'a') as char;
            if shift ^ caps_lock {
                base.to_ascii_uppercase()
            } else {
                base
            }
        }
        48 => if shift { ')' } else { '0' },
        49 => if shift { '!' } else { '1' },
        50 => if shift { '@' } else { '2' },
        51 => if shift { '#' } else { '3' },
        52 => if shift { '$' } else { '4' },
        53 => if shift { '%' } else { '5' },
        54 => if shift { '^' } else { '6' },
        55 => if shift { '&' } else { '7' },
        56 => if shift { '*' } else { '8' },
        57 => if shift { '(' } else { '9' },
        32 => ' ',
        186 => if shift { ':' } else { ';' },
        187 => if shift { '+' } else { '=' },
        188 => if shift { '<' } else { ',' },
        189 => if shift { '_' } else { '-' },
        190 => if shift { '>' } else { '.' },
        191 => if shift { '?' } else { '/' },
        192 => if shift { '~' } else { '`' },
        219 => if shift { '{' } else { '[' },
        220 => if shift { '|' } else { '\\' },
        221 => if shift { '}' } else { ']' },
        222 => if shift { '"' } else { '\'' },
        _ => return None,
    };
    Some(match layout {
        Target::English => us,
        Target::Thai => {
            let us_no_caps = if (65..=90).contains(&vk) {
                let base = (vk as u8 - b'A' + b'a') as char;
                if shift {
                    base.to_ascii_uppercase()
                } else {
                    base
                }
            } else {
                us
            };
            map_char(us_no_caps, Target::Thai)
        }
    })
}

impl Shortcut {
    pub const SHIFT_BACKSPACE: Self = Self::Chord {
        modifiers: SHIFT,
        key: 8,
    };

    pub fn capture_mode(self) -> CaptureMode {
        match self {
            Self::Single(_) => CaptureMode::Single,
            Self::Double(_) => CaptureMode::Double,
            Self::Chord { .. } => CaptureMode::Chord,
        }
    }

    pub fn valid(self) -> bool {
        match self {
            Self::Single(key) | Self::Double(key) => matches!(key, 160..=164),
            Self::Chord { modifiers, key } => {
                if modifiers & !(SHIFT | CTRL | ALT) != 0
                    || modifier(key) != 0
                    || key_name(key).is_none()
                {
                    return false;
                }
                let valid_mods = if modifiers == SHIFT {
                    matches!(key, 8 | 19 | 112..=135)
                } else {
                    modifiers & (CTRL | ALT) != 0
                };
                valid_mods
                    && !(modifiers & ALT != 0 && matches!(key, 9 | 27 | 115))
                    && !(modifiers & CTRL != 0 && matches!(key, 20 | 27))
                    && !(modifiers & (CTRL | ALT) == CTRL | ALT && key == 46)
            }
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Single(key) => format!("{} ×1", key_name(key).unwrap_or_default()),
            Self::Double(key) => format!("{} ×2", key_name(key).unwrap_or_default()),
            Self::Chord { modifiers, key } => {
                let mut label = String::new();
                for (mask, name) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
                    if modifiers & mask != 0 {
                        label.push_str(name);
                    }
                }
                label.push_str(&key_name(key).unwrap_or_default());
                label
            }
        }
    }

    pub fn encode(self) -> String {
        match self {
            Self::Single(key) => format!("single:{key}"),
            Self::Double(key) => format!("double:{key}"),
            Self::Chord { modifiers, key } => format!("chord:{modifiers}:{key}"),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let parts: Vec<_> = text.split(':').collect();
        let result = match parts.as_slice() {
            ["single", key] => Self::Single(key.parse().ok()?),
            ["double", key] => Self::Double(key.parse().ok()?),
            ["chord", modifiers, key] => Self::Chord {
                modifiers: modifiers.parse().ok()?,
                key: key.parse().ok()?,
            },
            _ => return None,
        };
        result.valid().then_some(result)
    }
}

#[derive(Default, Debug)]
pub struct Decision {
    pub consume: bool,
    pub trigger: bool,
    pub toggle_pause: bool,
    pub cancel_alt_menu: bool,
    pub invalidate: bool,
    pub typing: bool,
    pub completed_space: bool,
    pub recorded: bool,
    pub auto_action: Option<AutoAction>,
    pub remap_char: Option<char>,
}

#[derive(Default, Clone, Debug)]
pub struct TypingBuffer {
    pub word: String,
    pub completed: Option<String>,
    pub preceded_by_space: bool,
    pub window: isize,
    pub suppressed: String,
    pub learned_ignores: std::collections::HashSet<String>,
    pub pending_target: Option<(Target, LayoutTable, u64)>,
}

impl TypingBuffer {
    pub fn clear(&mut self) {
        self.word.clear();
        self.completed = None;
        self.preceded_by_space = false;
        self.suppressed.clear();
        self.pending_target = None;
    }

    pub fn sync_window(&mut self, window: isize) {
        if self.window != window {
            self.clear();
            self.window = window;
        }
    }

    pub fn learn_ignore(&mut self, token: &str) {
        let clean = token.trim();
        if !clean.is_empty() {
            if self.learned_ignores.len() >= 128 {
                self.learned_ignores.clear();
            }
            self.learned_ignores.insert(clean.to_owned());
        }
    }

    fn is_suppressed(&self, candidate: &str) -> bool {
        let trimmed = candidate.trim();
        if self
            .learned_ignores
            .iter()
            .any(|ig| trimmed == ig || ig.starts_with(trimmed))
        {
            return true;
        }
        !self.suppressed.is_empty()
            && (candidate == self.suppressed || candidate.starts_with(&self.suppressed))
    }
}

pub struct KeyEngine {
    shortcut: Shortcut,
    auto_space: bool,
    auto_live: bool,
    layout_mode: ThaiLayout,
    os_layouts: Vec<LayoutTable>,
    last_thai_hkl: isize,
    pressed: [bool; 256],
    suppressed: [bool; 256],
    last_tap: Option<(u64, isize)>,
    down_at: u64,
    tap_window: isize,
    space_window: isize,
    clean_tap: bool,
    last_key: u16,
    capture: Option<CaptureMode>,
    captured: Option<Result<Shortcut, &'static str>>,
    pub buffer: TypingBuffer,
}

impl KeyEngine {
    pub fn new(shortcut: Shortcut) -> Self {
        Self {
            shortcut,
            auto_space: false,
            auto_live: false,
            layout_mode: ThaiLayout::Auto,
            os_layouts: vec![LayoutTable::kedmanee()],
            last_thai_hkl: 0,
            pressed: [false; 256],
            suppressed: [false; 256],
            last_tap: None,
            down_at: 0,
            tap_window: 0,
            space_window: 0,
            clean_tap: false,
            last_key: 0,
            capture: None,
            captured: None,
            buffer: TypingBuffer::default(),
        }
    }

    pub fn set_auto_modes(&mut self, auto_space: bool, auto_live: bool) {
        self.auto_space = auto_space;
        self.auto_live = auto_live;
    }

    pub fn set_layout_mode(&mut self, mode: ThaiLayout) {
        self.layout_mode = mode;
    }

    pub fn layout_mode(&self) -> ThaiLayout {
        self.layout_mode
    }

    pub fn set_os_layouts(&mut self, layouts: Vec<LayoutTable>) {
        if !layouts.is_empty() {
            self.os_layouts = layouts;
        }
    }

    pub fn candidate_layouts(&self, active_hkl: isize) -> Vec<LayoutTable> {
        match self.layout_mode {
            ThaiLayout::Auto => {
                let mut list = self.os_layouts.clone();
                if list.is_empty() {
                    list.push(LayoutTable::kedmanee());
                }
                // Prioritize exact active Thai HKL, else most recently used Thai HKL
                let preferred = if active_hkl != 0 && list.iter().any(|l| l.hkl == active_hkl) {
                    active_hkl
                } else {
                    self.last_thai_hkl
                };
                if preferred != 0 {
                    if let Some(pos) = list.iter().position(|l| l.hkl == preferred) {
                        if pos > 0 {
                            let item = list.remove(pos);
                            list.insert(0, item);
                        }
                    }
                }
                list
            }
            specific => {
                let mut table = LayoutTable::builtin(specific);
                // Link to matching installed Windows Thai HKL if available
                if let Some(installed) = self
                    .os_layouts
                    .iter()
                    .find(|l| l.name == table.name)
                    .or_else(|| self.os_layouts.first())
                {
                    table.hkl = installed.hkl;
                    if installed.name == table.name {
                        table.en = installed.en;
                    }
                }
                vec![table]
            }
        }
    }

    pub fn configure(&mut self, shortcut: Shortcut) {
        self.shortcut = shortcut;
        self.last_tap = None;
        self.capture = None;
        self.last_key = 0;
    }

    pub fn reset_tap(&mut self) {
        self.last_tap = None;
        self.clean_tap = false;
    }

    pub fn interrupt(&mut self) {
        self.reset_tap();
        self.last_key = 0;
        self.space_window = 0;
        self.buffer.clear();
    }

    pub fn note_conversion(
        &mut self,
        window: isize,
        replacement: &str,
        target: Target,
        table: LayoutTable,
        now: u64,
        suppress_auto: bool,
    ) {
        self.buffer.sync_window(window);
        let trimmed = replacement.trim_end_matches(' ');
        let trimmed = trimmed.rsplit(char::is_whitespace).next().unwrap_or_default();
        if replacement.ends_with(' ') {
            self.buffer.word.clear();
            self.buffer.completed = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            self.buffer.preceded_by_space = true;
        } else {
            self.buffer.word = trimmed.to_owned();
            self.buffer.completed = None;
        }
        if suppress_auto {
            self.buffer.suppressed = trimmed.to_owned();
            self.buffer.learn_ignore(trimmed);
        } else {
            self.buffer.suppressed.clear();
        }
        if target == Target::Thai && table.hkl != 0 {
            self.last_thai_hkl = table.hkl;
        }
        self.buffer.pending_target = Some((target, table, now));
    }

    pub fn clear_learned_ignores(&mut self) {
        self.buffer.learned_ignores.clear();
    }

    pub fn manual_candidate(&self, window: isize) -> Option<(String, usize, bool)> {
        if self.buffer.window != window {
            return None;
        }
        if !self.buffer.word.is_empty() {
            let count = self.buffer.word.chars().count();
            Some((self.buffer.word.clone(), count, self.buffer.preceded_by_space))
        } else if let Some(prev) = &self.buffer.completed {
            let with_space = format!("{prev} ");
            let count = with_space.chars().count();
            Some((with_space, count, false))
        } else {
            None
        }
    }

    pub fn begin_capture(&mut self, mode: CaptureMode) {
        self.capture = Some(mode);
        self.captured = None;
        self.reset_tap();
    }

    pub fn cancel_capture(&mut self) {
        self.capture = None;
        self.captured = None;
    }

    pub fn take_capture(&mut self) -> Option<Result<Shortcut, &'static str>> {
        self.captured.take()
    }

    pub fn modifiers(&self) -> u8 {
        let mut mask = 0;
        for key in [160, 161, 162, 163, 164, 165, 91, 92] {
            if self.pressed[key] {
                mask |= modifier(key as u16);
            }
        }
        mask
    }

    #[cfg(test)]
    pub fn event(
        &mut self,
        key: u16,
        down: bool,
        now: u64,
        foreground: isize,
        eligible: bool,
    ) -> Decision {
        self.event_full(key, down, now, foreground, eligible, true, None, None, 0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn event_full(
        &mut self,
        key: u16,
        down: bool,
        now: u64,
        foreground: isize,
        eligible: bool,
        allow_pause_hotkey: bool,
        typed_char: Option<char>,
        active_layout: Option<Target>,
        active_hkl: isize,
    ) -> Decision {
        let mut result = Decision::default();
        if key > 255 {
            return result;
        }
        let was_down = self.pressed[key as usize];
        self.pressed[key as usize] = down;
        let mods = self.modifiers();

        if active_layout == Some(Target::Thai) && active_hkl != 0 {
            self.last_thai_hkl = active_hkl;
        }

        if self.suppressed[key as usize] {
            if !down {
                self.suppressed[key as usize] = false;
            }
            result.consume = true;
            return result;
        }

        if let Some(mode) = self.capture {
            result.consume = true;
            result.invalidate = down;
            if down {
                self.suppressed[key as usize] = true;
            }
            let candidate = match (mode, down, key) {
                (_, true, 27) => {
                    self.capture = None;
                    self.captured = Some(Err("ยกเลิกการตั้งคีย์ลัดแล้ว"));
                    result.recorded = true;
                    return result;
                }
                (CaptureMode::Single, true, _) => Some(Shortcut::Single(key)),
                (CaptureMode::Double, true, _) => Some(Shortcut::Double(key)),
                (CaptureMode::Chord, true, _) if modifier(key) == 0 => Some(Shortcut::Chord {
                    modifiers: mods,
                    key,
                }),
                _ => None,
            };
            if let Some(candidate) = candidate {
                self.capture = None;
                self.captured = Some(if candidate.valid() && !self.pressed[165] {
                    Ok(candidate)
                } else {
                    Err("ใช้ Alt ซ้าย หรือ Ctrl/Shift ซ้าย-ขวา สำหรับโหมดแตะปุ่ม หรือใช้ Ctrl/Alt + ปุ่มอื่น (หรือ Shift+Backspace)")
                });
                result.recorded = true;
            }
            return result;
        }

        // Global Pause / Resume hotkey: Ctrl + CapsLock (works even while paused!)
        if allow_pause_hotkey && down && key == 20 && mods == CTRL && !self.pressed[165] {
            result.consume = true;
            result.invalidate = true;
            self.suppressed[20] = true;
            if !was_down {
                result.toggle_pause = true;
            }
            self.interrupt();
            return result;
        }

        let component = match self.shortcut {
            Shortcut::Single(vk) | Shortcut::Double(vk) => key == vk,
            Shortcut::Chord { modifiers, .. } => {
                modifier(key) != 0 && modifier(key) & modifiers != 0
            }
        };

        if down {
            result.typing = typing_key(key, mods);
            result.invalidate = !component;
            self.last_key = key;
            if key == 32 && !was_down {
                self.space_window = foreground;
            }
        }

        if !eligible || self.pressed[165] || mods & WIN != 0 {
            if down {
                result.invalidate = true;
            }
            self.interrupt();
            return result;
        }

        self.buffer.sync_window(foreground);

        match self.shortcut {
            Shortcut::Single(vk) | Shortcut::Double(vk) => {
                if down && key == vk && !was_down {
                    self.clean_tap = mods == modifier(vk);
                    self.down_at = now;
                    self.tap_window = foreground;
                }
                if down && key != vk {
                    self.reset_tap();
                }
                if !down
                    && key == vk
                    && was_down
                    && self.clean_tap
                    && self.tap_window == foreground
                    && mods == 0
                    && now.saturating_sub(self.down_at) <= DOUBLE_MS
                {
                    result.cancel_alt_menu = vk == 164;
                    result.trigger = matches!(self.shortcut, Shortcut::Single(_))
                        || self.last_tap.is_some_and(|(time, window)| {
                            self.down_at.saturating_sub(time) <= DOUBLE_MS && window == foreground
                        });
                    self.last_tap = if result.trigger {
                        None
                    } else {
                        Some((now, foreground))
                    };
                    self.clean_tap = false;
                }
            }
            Shortcut::Chord { modifiers, key: vk } => {
                if down && key == vk && mods == modifiers {
                    result.consume = true;
                    self.suppressed[key as usize] = true;
                    result.trigger = !was_down;
                    result.cancel_alt_menu =
                        modifiers & ALT != 0 || modifiers & (CTRL | SHIFT) == (CTRL | SHIFT);
                    result.typing = false;
                    result.invalidate = false;
                    return result;
                }
            }
        }

        // Maintain TypingBuffer & check Auto-Switch modes across candidate layout(s)
        if down && !result.consume {
            if key == 229
                || (mods & (CTRL | ALT | WIN) != 0 && modifier(key) == 0)
                || matches!(key, 9 | 27 | 33..=40 | 45 | 46)
            {
                self.buffer.clear();
            } else if key == 8 && mods & (CTRL | ALT | WIN) == 0 {
                if !self.buffer.word.is_empty() {
                    self.buffer.word.pop();
                    if self.buffer.suppressed.len() > self.buffer.word.len() {
                        self.buffer.suppressed.clear();
                    }
                } else if let Some(prev) = self.buffer.completed.take() {
                    self.buffer.word = prev;
                    self.buffer.preceded_by_space = false;
                }
            } else if key == 13 && mods == 0 {
                if self.auto_space
                    && !self.buffer.word.is_empty()
                    && !self.buffer.is_suppressed(&self.buffer.word)
                {
                    let candidates = self.candidate_layouts(active_hkl);
                    if let Some((matched_span, replacement, target, matched)) =
                        detect_boundary_suffix_multi(&self.buffer.word, &candidates)
                    {
                        let matched = matched.clone();
                        let backspaces = matched_span.chars().count();
                        let (grapheme_backspaces, grapheme_prefix) = grapheme_deletion_plan(
                            &self.buffer.word,
                            matched_span,
                            self.buffer.preceded_by_space,
                        );
                        let original = matched_span.to_owned();
                        self.buffer.word.clear();
                        self.buffer.completed = None;
                        self.buffer.preceded_by_space = false;
                        if target == Target::Thai && matched.hkl != 0 {
                            self.last_thai_hkl = matched.hkl;
                        }
                        let target_hkl = matched.hkl;
                        let layout_name = matched.name;
                        self.buffer.pending_target = Some((target, matched, now));
                        result.consume = true;
                        self.suppressed[13] = true;
                        result.auto_action = Some(AutoAction {
                            kind: AutoKind::Enter,
                            original,
                            replacement,
                            backspaces,
                            grapheme_backspaces,
                            grapheme_prefix,
                            target,
                            target_hkl,
                            layout_name,
                            emit_enter: true,
                        });
                        return result;
                    }
                }
                self.buffer.clear();
            } else if key == 32 && mods & (CTRL | ALT | WIN) == 0 {
                if self.auto_space
                    && mods == 0
                    && !self.buffer.word.is_empty()
                    && !self.buffer.is_suppressed(&self.buffer.word)
                {
                    let with_space = format!("{} ", self.buffer.word);
                    let candidates = self.candidate_layouts(active_hkl);
                    if let Some((matched_span, replacement, target, matched)) =
                        detect_boundary_suffix_multi(&with_space, &candidates)
                    {
                        let matched = matched.clone();
                        let span_core = matched_span.trim_end_matches(' ');
                        let backspaces = span_core.chars().count();
                        let (grapheme_backspaces, grapheme_prefix) = grapheme_deletion_plan(
                            &self.buffer.word,
                            span_core,
                            self.buffer.preceded_by_space,
                        );
                        let original = span_core.to_owned();
                        self.buffer.word.clear();
                        let trimmed = replacement.trim_end_matches(' ').to_owned();
                        self.buffer.completed = (!trimmed.is_empty()).then_some(trimmed);
                        self.buffer.preceded_by_space = true;
                        if target == Target::Thai && matched.hkl != 0 {
                            self.last_thai_hkl = matched.hkl;
                        }
                        let target_hkl = matched.hkl;
                        let layout_name = matched.name;
                        self.buffer.pending_target = Some((target, matched, now));
                        result.consume = true;
                        self.suppressed[32] = true;
                        result.auto_action = Some(AutoAction {
                            kind: AutoKind::Space,
                            original,
                            replacement,
                            backspaces,
                            grapheme_backspaces,
                            grapheme_prefix,
                            target,
                            target_hkl,
                            layout_name,
                            emit_enter: false,
                        });
                        return result;
                    }
                }
                if !self.buffer.word.is_empty() {
                    self.buffer.completed = Some(std::mem::take(&mut self.buffer.word));
                } else {
                    self.buffer.completed = None;
                }
                self.buffer.preceded_by_space = true;
            } else if modifier(key) == 0 && mods & (CTRL | ALT | WIN) == 0 {
                if let Some(mut ch) = typed_char {
                    if !ch.is_control() {
                        let mut remapped = false;
                        if let Some((target, ref table, switched_at)) = self.buffer.pending_target {
                            if now.saturating_sub(switched_at) <= PENDING_LAYOUT_MS
                                && active_layout.is_some_and(|cur| cur != target)
                            {
                                ch = table.map_char(ch, target);
                                remapped = true;
                            } else if active_layout == Some(target)
                                || now.saturating_sub(switched_at) > PENDING_LAYOUT_MS
                            {
                                self.buffer.pending_target = None;
                            }
                        }
                        self.buffer.completed = None;
                        // Treat opening/closing parens on English layout as clean token boundaries so "(l;ylfu)" -> "(สวัสดี)"
                        if self.buffer.word.is_empty()
                            && active_layout == Some(Target::English)
                            && matches!(ch, '(' | ')' | '"' | '“' | '”')
                        {
                            return result;
                        }
                        if active_layout == Some(Target::English) && ch == ')' && !self.buffer.word.is_empty() {
                            self.buffer.clear();
                            return result;
                        }
                        // Clean script boundary: if the user switched between Thai and English
                        // without pressing Space (e.g. "ส่งfile" or "ส่งmflv["), start a new token
                        // so the previous word in the other script is never merged or corrupted.
                        if !self.buffer.word.is_empty() {
                            let buf_has_thai = self.buffer.word.chars().any(is_thai_char);
                            let buf_has_latin = self
                                .buffer
                                .word
                                .chars()
                                .any(|c| c.is_ascii_alphabetic());
                            let switched_th_to_en = buf_has_thai
                                && (ch.is_ascii_alphabetic()
                                    || (active_layout == Some(Target::English)
                                        && !is_thai_char(ch)));
                            let switched_en_to_th = buf_has_latin && is_thai_char(ch);
                            if switched_th_to_en || switched_en_to_th {
                                self.buffer.word.clear();
                                self.buffer.suppressed.clear();
                                self.buffer.preceded_by_space = false;
                            }
                        }
                        let prior_chars = self.buffer.word.chars().count();
                        if prior_chars < 512 {
                            self.buffer.word.push(ch);
                        } else {
                            self.buffer.word.clear();
                        }

                        if self.auto_live
                            && !self.buffer.word.is_empty()
                            && !self.buffer.is_suppressed(&self.buffer.word)
                        {
                            let candidates = self.candidate_layouts(active_hkl);
                            if let Some((matched_span, replacement, target, matched)) =
                                detect_live_suffix_multi(&self.buffer.word, &candidates)
                            {
                                let matched = matched.clone();
                                let backspaces = matched_span.chars().count().saturating_sub(1);
                                let last_len = ch.len_utf8();
                                let full_on_screen =
                                    &self.buffer.word[..self.buffer.word.len().saturating_sub(last_len)];
                                let span_on_screen =
                                    &matched_span[..matched_span.len().saturating_sub(last_len)];
                                let (grapheme_backspaces, grapheme_prefix) =
                                    grapheme_deletion_plan(
                                        full_on_screen,
                                        span_on_screen,
                                        self.buffer.preceded_by_space,
                                    );
                                let original = matched_span.to_owned();
                                self.buffer.word = replacement.clone();
                                if target == Target::Thai && matched.hkl != 0 {
                                    self.last_thai_hkl = matched.hkl;
                                }
                                let target_hkl = matched.hkl;
                                let layout_name = matched.name;
                                self.buffer.pending_target = Some((target, matched, now));
                                result.consume = true;
                                self.suppressed[key as usize] = true;
                                result.auto_action = Some(AutoAction {
                                    kind: AutoKind::Live,
                                    original,
                                    replacement,
                                    backspaces,
                                    grapheme_backspaces,
                                    grapheme_prefix,
                                    target,
                                    target_hkl,
                                    layout_name,
                                    emit_enter: false,
                                });
                                return result;
                            }
                        }

                        if remapped {
                            result.consume = true;
                            self.suppressed[key as usize] = true;
                            result.remap_char = Some(ch);
                            return result;
                        }
                    }
                }
            }
        }

        result.completed_space = !down
            && key == 32
            && was_down
            && self.last_key == 32
            && self.space_window == foreground
            && mods == 0
            && !result.consume;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_generic_modifiers_keep_the_correct_side() {
        assert_eq!(normalize_modifier(18, 0, false), 164);
        assert_eq!(normalize_modifier(18, 0, true), 165);
        assert_eq!(normalize_modifier(17, 0, true), 163);
        assert_eq!(normalize_modifier(16, 0x36, false), 161);
    }

    fn tap(e: &mut KeyEngine, key: u16, time: u64, window: isize) -> Decision {
        e.event(key, true, time, window, true);
        e.event(key, false, time + 20, window, true)
    }

    #[test]
    fn shift_backspace_and_ctrl_capslock_pause_work() {
        assert!(Shortcut::SHIFT_BACKSPACE.valid());
        assert_eq!(Shortcut::SHIFT_BACKSPACE.label(), "Shift+Backspace");
        assert_eq!(
            Shortcut::parse(&Shortcut::SHIFT_BACKSPACE.encode()),
            Some(Shortcut::SHIFT_BACKSPACE)
        );
        assert!(!Shortcut::Chord {
            modifiers: SHIFT,
            key: 65
        }
        .valid());

        let mut e = KeyEngine::new(Shortcut::SHIFT_BACKSPACE);
        e.event(160, true, 0, 1, true);
        let trig = e.event(8, true, 1, 1, true);
        assert!(trig.trigger && trig.consume);
        assert!(e.event(8, false, 2, 1, true).consume);
        e.event(160, false, 3, 1, true);

        e.event(162, true, 10, 1, false);
        let pause_dec = e.event_full(20, true, 11, 1, false, true, None, None, 0);
        assert!(pause_dec.toggle_pause && pause_dec.consume);
        assert!(e.event_full(20, false, 12, 1, false, true, None, None, 0).consume);
    }

    #[test]
    fn live_auto_switch_works_across_multiple_installed_thai_layouts_with_pending_remap() {
        let mut e = KeyEngine::new(Shortcut::Double(164));
        e.set_auto_modes(true, true);
        let mut ked = LayoutTable::kedmanee();
        ked.hkl = 0x1001;
        let mut man = LayoutTable::manoonchai();
        man.hkl = 0x2002;
        e.set_os_layouts(vec![ked, man]);

        // User has BOTH Kedmanee & Manoonchai installed, types "c,thp" ("ทดสอบ" in Manoonchai!)
        for (i, (vk, ch)) in [(67, 'c'), (188, ','), (84, 't'), (72, 'h')]
            .into_iter()
            .enumerate()
        {
            let t = i as u64 * 20;
            let d = e.event_full(
                vk,
                true,
                t,
                1,
                true,
                true,
                Some(ch),
                Some(Target::English),
                0x0409,
            );
            assert!(!d.consume && d.auto_action.is_none());
            e.event_full(
                vk,
                false,
                t + 5,
                1,
                true,
                true,
                None,
                Some(Target::English),
                0x0409,
            );
        }
        let fifth = e.event_full(
            80,
            true,
            100,
            1,
            true,
            true,
            Some('p'),
            Some(Target::English),
            0x0409,
        );
        assert!(fifth.consume);
        let action = fifth.auto_action.expect("should auto-detect Manoonchai ทดสอบ");
        assert_eq!(action.replacement, "ทดสอบ");
        assert_eq!(action.target_hkl, 0x2002); // Switches specifically to Manoonchai HKL!
        assert_eq!(action.layout_name, "มนูญชัย (Manoonchai)");
        assert_eq!(action.backspaces, 4);
        assert!(e
            .event_full(
                80,
                false,
                105,
                1,
                true,
                true,
                None,
                Some(Target::English),
                0x0409
            )
            .consume);

        // Next key ('n' -> 'ค' on Manoonchai!) arrives 10ms later before OS HKL switches:
        let next = e.event_full(
            78,
            true,
            115,
            1,
            true,
            true,
            Some('n'),
            Some(Target::English),
            0x0409,
        );
        assert!(next.consume);
        assert_eq!(next.remap_char, Some('ค'));
        assert_eq!(e.buffer.word, "ทดสอบค");
    }

    #[test]
    fn opening_parenthesis_and_session_learned_undo_persist_across_words() {
        let mut e = KeyEngine::new(Shortcut::Double(164));
        e.set_auto_modes(true, true);

        // Type "(l;ylfu" -> '(' stays untouched, "l;ylf" triggers at char 5 (4 backspaces) and 'u' remaps to 'ี'!
        e.event_full(57, true, 0, 1, true, true, Some('('), Some(Target::English), 0);
        e.event_full(57, false, 5, 1, true, true, None, Some(Target::English), 0);
        for (i, (vk, ch)) in [(76, 'l'), (186, ';'), (89, 'y'), (76, 'l')]
            .into_iter()
            .enumerate()
        {
            let t = 10 + i as u64 * 15;
            e.event_full(vk, true, t, 1, true, true, Some(ch), Some(Target::English), 0);
            e.event_full(vk, false, t + 5, 1, true, true, None, Some(Target::English), 0);
        }
        let f_dec = e.event_full(70, true, 80, 1, true, true, Some('f'), Some(Target::English), 0);
        let act = f_dec.auto_action.expect("should convert l;ylf inside parens");
        assert_eq!(act.replacement, "สวัสด");
        assert_eq!(act.backspaces, 4); // '(' was NOT deleted!
        e.event_full(70, false, 85, 1, true, true, None, Some(Target::English), 0);

        let u_dec = e.event_full(85, true, 95, 1, true, true, Some('u'), Some(Target::English), 0);
        assert_eq!(u_dec.remap_char, Some('ี'));
        assert_eq!(e.buffer.word, "สวัสดี");
        e.event_full(85, false, 100, 1, true, true, None, Some(Target::English), 0);

        // Undo learns to ignore "l;ylfu" (and its prefixes!) even after switching windows!
        e.note_conversion(1, "l;ylfu", Target::English, LayoutTable::kedmanee(), 120, true);
        e.interrupt();
        for (i, (vk, ch)) in [
            (76, 'l'),
            (186, ';'),
            (89, 'y'),
            (76, 'l'),
            (70, 'f'),
            (85, 'u'),
        ]
        .into_iter()
        .enumerate()
        {
            let t = 200 + i as u64 * 15;
            let d = e.event_full(vk, true, t, 2, true, true, Some(ch), Some(Target::English), 0);
            assert!(d.auto_action.is_none());
            e.event_full(vk, false, t + 5, 2, true, true, None, Some(Target::English), 0);
        }
    }

    #[test]
    fn space_and_enter_boundary_auto_switch_and_anti_loop_suppression() {
        let mut e = KeyEngine::new(Shortcut::Double(164));
        e.set_auto_modes(true, false);

        for (i, (vk, ch)) in [(87, 'w'), (70, 'f'), (72, 'h')].into_iter().enumerate() {
            let t = i as u64 * 20;
            e.event_full(vk, true, t, 1, true, true, Some(ch), Some(Target::English), 0);
            e.event_full(vk, false, t + 5, 1, true, true, None, Some(Target::English), 0);
        }
        let sp = e.event_full(32, true, 80, 1, true, true, Some(' '), Some(Target::English), 0);
        assert!(sp.consume);
        assert!(e.event_full(32, false, 85, 1, true, true, None, Some(Target::English), 0).consume);
        let action = sp.auto_action.unwrap();
        assert_eq!(action.kind, AutoKind::Space);
        assert_eq!(action.replacement, "ได้ ");
        assert_eq!(action.backspaces, 3);

        e.note_conversion(1, "wfh", Target::English, LayoutTable::kedmanee(), 100, true);
        let sp2 = e.event_full(
            32,
            true,
            120,
            1,
            true,
            true,
            Some(' '),
            Some(Target::English),
            0,
        );
        assert!(!sp2.consume && sp2.auto_action.is_none());

        e.interrupt();
        e.event_full(190, true, 200, 1, true, true, Some('.'), Some(Target::English), 0);
        e.event_full(190, false, 205, 1, true, true, None, Some(Target::English), 0);
        e.event_full(48, true, 210, 1, true, true, Some('0'), Some(Target::English), 0);
        e.event_full(48, false, 215, 1, true, true, None, Some(Target::English), 0);
        let ent = e.event_full(13, true, 220, 1, true, true, None, Some(Target::English), 0);
        assert!(ent.consume);
        let ent_act = ent.auto_action.unwrap();
        assert_eq!(ent_act.kind, AutoKind::Enter);
        assert_eq!(ent_act.replacement, "ใจ");
        assert_eq!(ent_act.backspaces, 2);
        assert!(ent_act.emit_enter);
    }

    #[test]
    fn double_alt_requires_clean_taps_same_window_and_deadline() {
        let mut e = KeyEngine::new(Shortcut::Double(164));
        assert!(!tap(&mut e, 164, 0, 1).trigger);
        assert!(tap(&mut e, 164, 200, 1).trigger);
        tap(&mut e, 164, 1000, 1);
        assert!(!tap(&mut e, 164, 1500, 1).trigger);
        assert!(!tap(&mut e, 164, 1600, 2).trigger);
        e.event(164, true, 1700, 2, true);
        assert!(!e.event(9, true, 1701, 2, true).consume);
        e.event(9, false, 1702, 2, true);
        let result = e.event(164, false, 1703, 2, true);
        assert!(!result.trigger && !result.cancel_alt_menu);
    }

    #[test]
    fn second_tap_deadline_measures_the_gap_not_the_second_hold() {
        let mut e = KeyEngine::new(Shortcut::Double(164));
        assert!(!tap(&mut e, 164, 0, 1).trigger);
        e.event(164, true, 400, 1, true);
        let release = e.event(164, false, 600, 1, true);
        assert!(release.trigger && release.cancel_alt_menu);

        tap(&mut e, 164, 1000, 1);
        e.event(164, true, 1421, 1, true);
        assert!(!e.event(164, false, 1450, 1, true).trigger);
        e.interrupt();
        tap(&mut e, 164, 2000, 1);
        e.event(164, true, 2100, 1, true);
        assert!(!e.event(164, false, 2501, 1, true).trigger);
    }

    #[test]
    fn single_tap_fires_on_release_without_breaking_chords_or_focus_guards() {
        for key in 160..=164 {
            let mut e = KeyEngine::new(Shortcut::Single(key));
            let down = e.event(key, true, 0, 1, true);
            assert!(!down.trigger && !down.consume && !down.invalidate);
            assert!(!e.event(key, true, 1, 1, true).trigger);
            let up = e.event(key, false, 20, 1, true);
            assert!(up.trigger && !up.consume && !up.invalidate);
            assert_eq!(up.cancel_alt_menu, key == 164);
            assert!(!e.event(key, false, 21, 1, true).trigger);

            e.event(key, true, 100, 1, true);
            assert!(!e.event(65, true, 110, 1, true).consume);
            e.event(65, false, 120, 1, true);
            assert!(!e.event(key, false, 130, 1, true).trigger);

            e.event(key, true, 200, 1, true);
            assert!(!e.event(key, false, 220, 2, true).trigger);
            e.event(key, true, 300, 1, true);
            assert!(!e.event(key, false, 800, 1, true).trigger);
            e.event(key, true, 900, 1, true);
            e.interrupt();
            assert!(!e.event(key, false, 920, 1, true).trigger);
            e.event(key, true, 1000, 1, true);
            assert!(!e.event(key, false, 1020, 1, false).trigger);
        }
        let mut e = KeyEngine::new(Shortcut::Single(164));
        e.event(162, true, 0, 1, true);
        e.event(164, true, 1, 1, true);
        e.event(162, false, 2, 1, true);
        assert!(!e.event(164, false, 3, 1, true).trigger);
    }

    #[test]
    fn single_capture_and_configuration_round_trip() {
        let mut e = KeyEngine::new(Shortcut::Double(164));
        e.begin_capture(CaptureMode::Single);
        assert!(e.event(164, true, 0, 1, true).recorded);
        assert_eq!(e.take_capture(), Some(Ok(Shortcut::Single(164))));
        assert!(e.event(164, false, 1, 1, true).consume);
        e.configure(Shortcut::Single(164));
        assert!(tap(&mut e, 164, 100, 1).trigger);
        for key in 160..=164 {
            let shortcut = Shortcut::Single(key);
            assert_eq!(Shortcut::parse(&shortcut.encode()), Some(shortcut));
            assert!(shortcut.label().ends_with("×1"));
        }
        for value in ["single:165", "single:65", "single:999", "single:-1"] {
            assert!(Shortcut::parse(value).is_none());
        }
    }

    #[test]
    fn chord_ignores_repeat_preserves_other_chords_and_undo_generation() {
        let mut e = KeyEngine::new(Shortcut::Chord {
            modifiers: CTRL,
            key: 32,
        });
        assert!(!e.event(162, true, 0, 1, true).invalidate);
        let d = e.event(32, true, 1, 1, true);
        assert!(d.trigger && d.consume && !d.invalidate);
        assert!(!e.event(32, true, 2, 1, true).trigger);
        assert!(e.event(32, false, 3, 1, true).consume);
        assert!(e.event(67, true, 4, 1, true).invalidate);
    }

    #[test]
    fn typing_filter_and_space_completion_exclude_navigation_and_shortcuts() {
        assert!(typing_key(65, SHIFT));
        assert!(!typing_key(37, 0));
        assert!(!typing_key(65, CTRL));
        let mut e = KeyEngine::new(Shortcut::Double(164));
        e.event(32, true, 0, 1, true);
        assert!(e.event(32, false, 1, 1, true).completed_space);
        assert!(!tap(&mut e, 164, 2, 1).completed_space);
        e.event(32, true, 10, 1, true);
        assert!(!e.event(32, false, 11, 2, true).completed_space);
        e.event(32, true, 20, 1, true);
        e.interrupt();
        assert!(!e.event(32, false, 21, 1, true).completed_space);
    }

    #[test]
    fn captures_chord_and_rejects_reserved_and_altgr() {
        let mut e = KeyEngine::new(Shortcut::Double(164));
        e.begin_capture(CaptureMode::Chord);
        e.event(162, true, 0, 1, true);
        assert!(e.event(32, true, 1, 1, true).recorded);
        assert_eq!(
            e.take_capture(),
            Some(Ok(Shortcut::Chord {
                modifiers: CTRL,
                key: 32
            }))
        );
        assert!(e.event(32, false, 2, 1, true).consume);
        assert!(e.event(162, false, 3, 1, true).consume);
        assert!(!Shortcut::Chord {
            modifiers: ALT,
            key: 9
        }
        .valid());
        assert!(!Shortcut::Double(165).valid());
        for shortcut in [
            Shortcut::Double(164),
            Shortcut::Chord {
                modifiers: CTRL,
                key: 32,
            },
        ] {
            assert_eq!(Shortcut::parse(&shortcut.encode()), Some(shortcut));
        }
    }

    #[test]
    fn alt_chord_marks_menu_suppression_and_long_holds_are_not_double_taps() {
        let mut e = KeyEngine::new(Shortcut::Chord {
            modifiers: ALT,
            key: 81,
        });
        e.event(164, true, 0, 1, true);
        let result = e.event(81, true, 1, 1, true);
        assert!(result.trigger && result.cancel_alt_menu);
        let mut e = KeyEngine::new(Shortcut::Double(164));
        tap(&mut e, 164, 0, 1);
        e.event(164, true, 30, 1, true);
        assert!(!e.event(164, false, 500, 1, true).trigger);
    }

    #[test]
    fn unspaced_thai_english_mixing_never_clobbers_previous_word() {
        let mut e = KeyEngine::new(Shortcut::Double(164));
        e.set_auto_modes(true, true);
        let mut ked = LayoutTable::kedmanee();
        ked.hkl = 0x1001;
        e.set_os_layouts(vec![ked]);

        // Case 1: Type "ส่ง" in Thai, switch to EN without Space, type mistyped "mflv[" ("ทดสอบ")
        // -> must reset token at 'm' and ONLY backspace 4 chars ("mflv"), leaving "ส่ง" intact!
        let mut t = 0u64;
        for ch in ['ส', '่', 'ง'] {
            let d = e.event_full(65, true, t, 1, true, true, Some(ch), Some(Target::Thai), 0x1001);
            assert!(d.auto_action.is_none());
            e.event_full(65, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
            t += 20;
        }
        assert_eq!(e.buffer.word, "ส่ง");
        for (vk, ch) in [(77, 'm'), (70, 'f'), (76, 'l'), (86, 'v')] {
            let d = e.event_full(vk, true, t, 1, true, true, Some(ch), Some(Target::English), 0x0409);
            assert!(d.auto_action.is_none());
            e.event_full(vk, false, t + 5, 1, true, true, None, Some(Target::English), 0x0409);
            t += 20;
        }
        assert_eq!(e.buffer.word, "mflv");
        let last = e.event_full(219, true, t, 1, true, true, Some('['), Some(Target::English), 0x0409);
        let act = last.auto_action.expect("should convert only mflv[");
        assert_eq!(act.original, "mflv[");
        assert_eq!(act.replacement, "ทดสอบ");
        assert_eq!(act.backspaces, 4); // "ส่ง" untouched!

        // Case 2: Type "ส่ง" in Thai, forget to switch to EN (no Space), type "ะำหะ" ("test")
        // -> live suffix isolation converts ONLY "ะำหะ" -> "test" with 3 backspaces!
        e.interrupt();
        for ch in ['ส', '่', 'ง', 'ะ', 'ำ', 'ห'] {
            let d = e.event_full(65, true, t, 1, true, true, Some(ch), Some(Target::Thai), 0x1001);
            assert!(d.auto_action.is_none(), "unexpected trigger at {ch}");
            e.event_full(65, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
            t += 20;
        }
        let finish = e.event_full(84, true, t, 1, true, true, Some('ะ'), Some(Target::Thai), 0x1001);
        let act2 = finish.auto_action.expect("should isolate and convert ะำหะ -> test");
        assert_eq!(act2.original, "ะำหะ");
        assert_eq!(act2.replacement, "test");
        assert_eq!(act2.backspaces, 3); // ONLY "ะำห" deleted; "ส่ง" untouched!

        // Case 3: Type "ส่ง" in Thai, forget to switch to EN (no Space), type "ดรสำ" ("file") + Space
        // -> boundary suffix isolation converts ONLY "ดรสำ" -> "file " with 4 backspaces!
        e.interrupt();
        for ch in ['ส', '่', 'ง', 'ด', 'ร', 'ส', 'ำ'] {
            let d = e.event_full(65, true, t, 1, true, true, Some(ch), Some(Target::Thai), 0x1001);
            assert!(d.auto_action.is_none(), "unexpected trigger at {ch}");
            e.event_full(65, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
            t += 20;
        }
        let space = e.event_full(32, true, t, 1, true, true, Some(' '), Some(Target::Thai), 0x1001);
        let act3 = space.auto_action.expect("should isolate and convert ดรสำ -> file on Space");
        assert_eq!(act3.original, "ดรสำ");
        assert_eq!(act3.replacement, "file ");
        assert_eq!(act3.backspaces, 4); // ONLY "ดรสำ" deleted; "ส่ง" untouched!
    }

    #[test]
    fn terminal_grapheme_backspaces_preserve_preceding_thai_and_space() {
        assert_eq!(grapheme_backspace_count("เระ้ี"), 3);
        assert_eq!(grapheme_backspace_count("้ำสส"), 3);
        assert_eq!(grapheme_backspace_count("ะำห"), 2);
        assert_eq!(grapheme_backspace_count("สวัสดี"), 4);

        let mut e = KeyEngine::new(Shortcut::Double(164));
        e.set_auto_modes(true, true);
        let mut ked = LayoutTable::kedmanee();
        ked.hkl = 0x1001;
        e.set_os_layouts(vec![ked]);

        // Regression: "ขึ้น เระ้ีิ" ("ขึ้น github") must send 3 grapheme backspaces in terminals,
        // NOT 5 (which ate the space and 'น' turning it into "ขึ้github").
        let mut t = 0u64;
        for ch in ['ข', 'ึ', '้', 'น'] {
            e.event_full(65, true, t, 1, true, true, Some(ch), Some(Target::Thai), 0x1001);
            e.event_full(65, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
            t += 20;
        }
        e.event_full(32, true, t, 1, true, true, Some(' '), Some(Target::Thai), 0x1001);
        e.event_full(32, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
        t += 20;
        for ch in ['เ', 'ร', 'ะ', '้', 'ี'] {
            let d = e.event_full(65, true, t, 1, true, true, Some(ch), Some(Target::Thai), 0x1001);
            assert!(d.auto_action.is_none());
            e.event_full(65, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
            t += 20;
        }
        let fin = e.event_full(66, true, t, 1, true, true, Some('ิ'), Some(Target::Thai), 0x1001);
        let act = fin.auto_action.expect("should detect github");
        assert_eq!(act.replacement, "github");
        assert_eq!(act.backspaces, 5); // GUI codepoint mode
        assert_eq!(act.grapheme_backspaces, 3); // Terminal grapheme mode: เ, ร, ะ้ี
        assert_eq!(act.grapheme_prefix, "");

        // Leading combining mark after Space: "ขึ้น ้ำสส" ("ขึ้น hell", live-triggers at 4th char)
        // In grapheme terminals, " ้ำ" is 1 cluster so backspace deletes the space too -> re-emit " "!
        e.interrupt();
        e.event_full(65, true, t, 1, true, true, Some('ข'), Some(Target::Thai), 0x1001);
        e.event_full(65, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
        t += 20;
        e.event_full(32, true, t, 1, true, true, Some(' '), Some(Target::Thai), 0x1001);
        e.event_full(32, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
        t += 20;
        for ch in ['้', 'ำ', 'ส'] {
            let d = e.event_full(65, true, t, 1, true, true, Some(ch), Some(Target::Thai), 0x1001);
            assert!(d.auto_action.is_none());
            e.event_full(65, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
            t += 20;
        }
        let fin2 = e.event_full(76, true, t, 1, true, true, Some('ส'), Some(Target::Thai), 0x1001);
        let act2 = fin2.auto_action.expect("should detect hell");
        assert_eq!(act2.replacement, "hell");
        assert_eq!(act2.backspaces, 3);
        assert_eq!(act2.grapheme_backspaces, 2); // [ ้ำ], [ส]
        assert_eq!(act2.grapheme_prefix, " ");
        e.event_full(76, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
        t += 20;

        // Unspaced attached suffix with leading combining mark: "สวัสดี้ำสส" -> re-emit "ดี" + "hell"
        e.interrupt();
        for ch in ['ส', 'ว', 'ั', 'ส', 'ด', 'ี', '้', 'ำ', 'ส'] {
            let d = e.event_full(65, true, t, 1, true, true, Some(ch), Some(Target::Thai), 0x1001);
            assert!(d.auto_action.is_none());
            e.event_full(65, false, t + 5, 1, true, true, None, Some(Target::Thai), 0x1001);
            t += 20;
        }
        let fin3 = e.event_full(76, true, t, 1, true, true, Some('ส'), Some(Target::Thai), 0x1001);
        let act3 = fin3.auto_action.expect("should detect attached hell");
        assert_eq!(act3.replacement, "hell");
        assert_eq!(act3.backspaces, 3);
        assert_eq!(act3.grapheme_backspaces, 2); // [ดี้ำ], [ส]
        assert_eq!(act3.grapheme_prefix, "ดี");
    }
}

pub const EN: &str = "`1234567890-=qwertyuiop[]\\asdfghjkl;'zxcvbnm,./~!@#$%^&*()_+QWERTYUIOP{}|ASDFGHJKL:\"ZXCVBNM<>?";

/// Standard Thai Kedmanee (`0000041E` / `0002041E`)
pub const TH_KEDMANEE: &str = "_ๅ/-ภถุึคตจขชๆไำพะัีรนยบลฃฟหกดเ้่าสวงผปแอิืทมใฝ%+๑๒๓๔ู฿๕๖๗๘๙๐\"ฎฑธํ๊ณฯญฐ,ฅฤฆฏโฌ็๋ษศซ.()ฉฮฺ์?ฒฬฦ";

/// Official Windows Thai Pattachote (`0001041E` / `0003041E`, verified against `kbdth1.dll`)
pub const TH_PATTACHOTE: &str = "_=๒๓๔๕\u{0e39}๗๘๙๐๑๖\u{0e47}ตยอร\u{0e48}ดมวแใฌๅ\u{0e49}ทงก\u{0e31}\u{0e35}านเไขบปลห\u{0e34}คสะจพ฿+\"/,?\u{0e38}_.()-%\u{0e4a}ฤๆญษ\u{0e36}ฝซถฒฯฦ\u{0e4d}\u{0e4b}ธำณ\u{0e4c}\u{0e37}ผชโฆฑฎฏฐภ\u{0e31}ศฮฟฉฬ";

/// Official Thai Manoonchai v1.0 (`มนูญชัย`)
pub const TH_MANOONCHAI: &str = "`1234567890-=ใตหลสป\u{0e31}ก\u{0e34}บ\u{0e47}ฬฯงเรนมอา\u{0e48}\u{0e49}ว\u{0e37}\u{0e38}ไทยจค\u{0e35}ดะ\u{0e39}~!@#$%^&*()_+ฒฏซญฟฉ\u{0e36}ธฐฎฆฑฌษถแชพผำขโภ\"ฤฝๆณ\u{0e4a}\u{0e4b}\u{0e4c}ศฮ?";

pub const KEY_SLOTS: usize = 94;

/// Standard US ANSI hardware scan codes corresponding 1-to-1 with the 47 unshifted + 47 shifted slots in `EN`.
pub const ANSI_SCANCODES: [u32; 47] = [
    0x29, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, // `1234567890-=
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x2B, // qwertyuiop[]\
    0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, // asdfghjkl;'
    0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, // zxcvbnm,./
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Thai,
    English,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ThaiLayout {
    #[default]
    Auto,
    Kedmanee,
    Pattachote,
    Manoonchai,
}

impl ThaiLayout {
    pub const ALL: [Self; 4] = [
        Self::Auto,
        Self::Kedmanee,
        Self::Pattachote,
        Self::Manoonchai,
    ];

    pub fn encode(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Kedmanee => "kedmanee",
            Self::Pattachote => "pattachote",
            Self::Manoonchai => "manoonchai",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "auto" => Some(Self::Auto),
            "kedmanee" => Some(Self::Kedmanee),
            "pattachote" => Some(Self::Pattachote),
            "manoonchai" => Some(Self::Manoonchai),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "อัตโนมัติ (Auto-detect)",
            Self::Kedmanee => "ไทย เกษมณี (Kedmanee)",
            Self::Pattachote => "ไทย ปัตตะโชติ (Pattachote)",
            Self::Manoonchai => "ไทย มนูญชัย (Manoonchai)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutTable {
    pub en: [char; KEY_SLOTS],
    pub th: [char; KEY_SLOTS],
    pub hkl: isize,
    pub name: &'static str,
}

impl LayoutTable {
    pub fn from_strs(en_str: &str, th_str: &str, hkl: isize, name: &'static str) -> Self {
        let mut en = ['\0'; KEY_SLOTS];
        let mut th = ['\0'; KEY_SLOTS];
        for (i, c) in en_str.chars().take(KEY_SLOTS).enumerate() {
            en[i] = c;
        }
        for (i, c) in th_str.chars().take(KEY_SLOTS).enumerate() {
            th[i] = c;
        }
        Self { en, th, hkl, name }
    }

    pub fn kedmanee() -> Self {
        Self::from_strs(EN, TH_KEDMANEE, 0, "เกษมณี (Kedmanee)")
    }

    pub fn pattachote() -> Self {
        Self::from_strs(EN, TH_PATTACHOTE, 0, "ปัตตะโชติ (Pattachote)")
    }

    pub fn manoonchai() -> Self {
        Self::from_strs(EN, TH_MANOONCHAI, 0, "มนูญชัย (Manoonchai)")
    }

    pub fn builtin(kind: ThaiLayout) -> Self {
        match kind {
            ThaiLayout::Auto | ThaiLayout::Kedmanee => Self::kedmanee(),
            ThaiLayout::Pattachote => Self::pattachote(),
            ThaiLayout::Manoonchai => Self::manoonchai(),
        }
    }

    pub fn identify_thai_name(th: &[char; KEY_SLOTS]) -> &'static str {
        // Indices 26..30 correspond to physical 'a', 's', 'd', 'f'
        match (th[26], th[27], th[28], th[29]) {
            ('ฟ', 'ห', 'ก', 'ด') => "เกษมณี (Kedmanee)",
            ('\u{0e49}', 'ท', 'ง', 'ก') => "ปัตตะโชติ (Pattachote)",
            ('ง', 'เ', 'ร', 'น') => "มนูญชัย (Manoonchai)",
            _ => "ผังไทยกำหนดเอง (Custom)",
        }
    }

    pub fn identify_en_name(en: &[char; KEY_SLOTS]) -> &'static str {
        // Indices 13..19 correspond to physical 'q', 'w', 'e', 'r', 't', 'y'
        match (en[13], en[14], en[15], en[16], en[17], en[18]) {
            ('q', 'w', 'e', 'r', 't', 'y') => "QWERTY",
            ('\'', ',', '.', 'p', 'y', 'f') => "Dvorak",
            ('q', 'w', 'f', 'p', 'g', 'j') => "Colemak",
            _ => "Custom EN",
        }
    }

    pub fn map_char(&self, c: char, target: Target) -> char {
        let (from, to) = match target {
            Target::Thai => (&self.en, &self.th),
            Target::English => (&self.th, &self.en),
        };
        for i in 0..KEY_SLOTS {
            if from[i] != '\0' && to[i] != '\0' && from[i] == c {
                return to[i];
            }
        }
        c
    }

    pub fn maps_non_alpha_to_thai_letter(&self, c: char) -> bool {
        if c.is_ascii_alphabetic() {
            return false;
        }
        for i in 0..KEY_SLOTS {
            if self.en[i] == c {
                let th_c = self.th[i];
                return ('\u{0e01}'..='\u{0e4e}').contains(&th_c);
            }
        }
        false
    }

    pub fn convert(&self, text: &str) -> Option<(String, Target)> {
        let thai = text.chars().any(|c| ('\u{0e00}'..='\u{0e7f}').contains(&c));
        let latin = text.chars().any(|c| c.is_ascii_alphabetic());
        if thai && latin {
            return None;
        }
        let target = if thai {
            Target::English
        } else if latin || self.has_symbol_thai_word(text) {
            Target::Thai
        } else {
            return None;
        };
        let converted: String = text.chars().map(|c| self.map_char(c, target)).collect();
        (converted != text).then_some((converted, target))
    }

    fn has_symbol_thai_word(&self, text: &str) -> bool {
        let trimmed = text.trim();
        if trimmed.chars().count() < 2 {
            return false;
        }
        if !trimmed
            .chars()
            .any(|c| self.maps_non_alpha_to_thai_letter(c) && !c.is_ascii_digit())
        {
            return false;
        }
        let mut chars = trimmed.chars();
        if let Some(first) = chars.next() {
            if !first.is_ascii_alphanumeric() && chars.all(|c| c == first) {
                return false;
            }
        }
        let mapped: String = trimmed
            .chars()
            .map(|c| self.map_char(c, Target::Thai))
            .collect();
        mapped
            .split_whitespace()
            .all(|part| is_valid_thai_orthography(part, true))
    }
}

pub fn map_char(c: char, target: Target) -> char {
    LayoutTable::kedmanee().map_char(c, target)
}

pub fn is_thai_consonant(c: char) -> bool {
    ('\u{0e01}'..='\u{0e2e}').contains(&c) && c != '\u{0e24}' && c != '\u{0e26}'
}

pub fn is_pre_vowel(c: char) -> bool {
    matches!(c, '\u{0e40}'..='\u{0e44}')
}

pub fn is_upper_lower_vowel(c: char) -> bool {
    matches!(c, '\u{0e31}' | '\u{0e34}'..='\u{0e39}')
}

pub fn is_tone(c: char) -> bool {
    matches!(c, '\u{0e48}'..='\u{0e4b}')
}

pub fn is_valid_thai_orthography(word: &str, complete: bool) -> bool {
    let word = word.trim();
    if word.is_empty() {
        return false;
    }
    let chars: Vec<char> = word.chars().collect();
    let first = chars[0];
    if !(is_thai_consonant(first) || matches!(first, 'ฤ' | 'ฦ') || is_pre_vowel(first)) {
        return false;
    }
    for &c in &chars {
        let allowed = is_thai_consonant(c)
            || matches!(c, 'ฤ' | 'ฦ' | 'ๅ' | 'ะ' | 'า' | 'ำ' | '็' | '์' | 'ๆ')
            || is_pre_vowel(c)
            || is_upper_lower_vowel(c)
            || is_tone(c);
        if !allowed {
            return false;
        }
    }
    if complete {
        if let Some(&last) = chars.last() {
            if is_pre_vowel(last) || last == '\u{0e31}' {
                return false;
            }
        }
    }
    for pair in chars.windows(2) {
        let (prev, curr) = (pair[0], pair[1]);
        if curr == 'ๅ' && !matches!(prev, 'ฤ' | 'ฦ') {
            return false;
        }
        if is_pre_vowel(prev) && !is_thai_consonant(curr) {
            return false;
        }
        if is_upper_lower_vowel(prev)
            && (is_upper_lower_vowel(curr) || matches!(curr, 'ะ' | 'า' | 'ำ' | '็'))
        {
            return false;
        }
        if is_tone(prev)
            && (is_tone(curr) || is_upper_lower_vowel(curr) || matches!(curr, '็' | '์'))
        {
            return false;
        }
        if prev == '็'
            && !(is_thai_consonant(curr)
                || matches!(curr, 'ฤ' | 'ฦ' | 'ๆ')
                || is_pre_vowel(curr))
        {
            return false;
        }
        if prev == '์'
            && !(is_thai_consonant(curr)
                || matches!(curr, 'ฤ' | 'ฦ' | 'ๆ')
                || is_pre_vowel(curr))
        {
            return false;
        }
        if matches!(prev, 'ะ' | 'ำ')
            && !(is_thai_consonant(curr)
                || matches!(curr, 'ฤ' | 'ฦ' | 'ๆ')
                || is_pre_vowel(curr))
        {
            return false;
        }
        if prev == 'า'
            && !(is_thai_consonant(curr)
                || matches!(curr, 'ฤ' | 'ฦ' | 'ะ' | 'ๆ')
                || is_pre_vowel(curr))
        {
            return false;
        }
        if prev == 'ๆ'
            && !(is_thai_consonant(curr) || matches!(curr, 'ฤ' | 'ฦ') || is_pre_vowel(curr))
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
pub fn convert(text: &str) -> Option<(String, Target)> {
    LayoutTable::kedmanee().convert(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtin_layout_tables_have_exact_slot_counts_and_identifiable_fingerprints() {
        assert_eq!(EN.chars().count(), KEY_SLOTS);
        assert_eq!(TH_KEDMANEE.chars().count(), KEY_SLOTS);
        assert_eq!(TH_PATTACHOTE.chars().count(), KEY_SLOTS);
        // Wait: check TH_MANOONCHAI length!
        assert_eq!(TH_MANOONCHAI.chars().count(), KEY_SLOTS);

        let ked = LayoutTable::kedmanee();
        let pat = LayoutTable::pattachote();
        let man = LayoutTable::manoonchai();
        assert_eq!(LayoutTable::identify_thai_name(&ked.th), "เกษมณี (Kedmanee)");
        assert_eq!(
            LayoutTable::identify_thai_name(&pat.th),
            "ปัตตะโชติ (Pattachote)"
        );
        assert_eq!(
            LayoutTable::identify_thai_name(&man.th),
            "มนูญชัย (Manoonchai)"
        );
    }

    #[test]
    fn pattachote_and_manoonchai_convert_both_directions() {
        let pat = LayoutTable::pattachote();
        assert_eq!(pat.convert("mogmuh"), Some(("สวัสดี".into(), Target::Thai)));
        assert_eq!(pat.convert("สวัสดี"), Some(("mogmuh".into(), Target::English)));
        assert_eq!(pat.convert("sumrz"), Some(("ทดสอบ".into(), Target::Thai)));
        assert_eq!(pat.convert("ียเเว"), Some(("hello".into(), Target::English)));
        assert_eq!(pat.convert("[."), Some(("ใจ".into(), Target::Thai)));

        let man = LayoutTable::manoonchai();
        assert_eq!(man.convert("t;ut,m"), Some(("สวัสดี".into(), Target::Thai)));
        assert_eq!(man.convert("สวัสดี"), Some(("t;ut,m".into(), Target::English)));
        assert_eq!(man.convert("c,thp"), Some(("ทดสอบ".into(), Target::Thai)));
        assert_eq!(man.convert("อห้้ิ"), Some(("hello".into(), Target::English)));
        assert_eq!(man.convert(",/"), Some(("ดู".into(), Target::Thai)));
    }

    #[test]
    fn requested_example_both_directions() {
        assert_eq!(convert("c]h;"), Some(("แล้ว".into(), Target::Thai)));
        assert_eq!(convert("แล้ว"), Some(("c]h;".into(), Target::English)));
        assert_eq!(convert("hello"), Some(("้ำสสน".into(), Target::Thai)));
    }

    #[test]
    fn symbol_only_thai_words_convert_both_ways() {
        for (en, th) in [
            ("8'", "คง"),
            ("]'", "ลง"),
            (".0", "ใจ"),
            (".[", "ใบ"),
            (";'", "วง"),
            ("='", "ชง"),
            ("'^", "งู"),
            ("56'", "ถุง"),
            ("]6'", "ลุง"),
        ] {
            assert_eq!(convert(en), Some((th.into(), Target::Thai)), "{en}");
            assert_eq!(convert(th), Some((en.into(), Target::English)), "{th}");
        }
    }

    #[test]
    fn leading_thai_marks_round_trip_without_reordering_or_removal() {
        for (english, thai) in [("n", "ื"), ("b", "ิ"), ("notify", "ืนะรดั"), ("hello", "้ำสสน")]
        {
            assert_eq!(convert(english), Some((thai.into(), Target::Thai)));
            assert_eq!(convert(thai), Some((english.into(), Target::English)));
            assert_eq!(
                convert(&format!(" {thai} ")),
                Some((format!(" {english} "), Target::English))
            );
        }
    }

    #[test]
    fn ambiguous_text_is_untouched() {
        for text in ["", "123", "3.14", "1,000", "...", "===", "ไทยabc", "😀", " \t\n"] {
            assert_eq!(convert(text), None, "{text}");
        }
    }
}

use crate::{
    convert::{
        is_pre_vowel, is_tone, is_upper_lower_vowel, is_valid_thai_orthography, LayoutTable, Target,
    },
    dict,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{Globalization::*, System::Com::*},
};

fn lexical(word: &str, language: Target) -> Option<&str> {
    let word = word.trim();
    let word = word.trim_matches(|c: char| c.is_ascii_punctuation() && c != '\'' && c != '-');
    let valid = match language {
        Target::English => {
            word.chars().any(|c| c.is_ascii_alphabetic())
                && word
                    .chars()
                    .all(|c| c.is_ascii_alphabetic() || c == '\'' || c == '-')
        }
        Target::Thai => is_valid_thai_orthography(word, true),
    };
    valid.then_some(word)
}

pub fn is_known_english_fast(word: &str) -> bool {
    let word = word.trim().trim_matches(|c: char| {
        matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | '"' | '(' | ')' | '[' | ']')
    });
    if word.is_empty() || !word.chars().all(|c| c.is_ascii_alphabetic() || c == '\'') {
        return false;
    }
    let lower = word.to_ascii_lowercase();
    if dict::contains_english_lower(&lower) {
        return true;
    }
    if let Some(stem) = lower
        .strip_suffix("'s")
        .or_else(|| lower.strip_suffix("n't"))
        .or_else(|| lower.strip_suffix("'re"))
        .or_else(|| lower.strip_suffix("'ve"))
        .or_else(|| lower.strip_suffix("'ll"))
        .or_else(|| lower.strip_suffix("'d"))
        .or_else(|| lower.strip_suffix("'m"))
    {
        if !stem.is_empty() && dict::contains_english_lower(stem) {
            return true;
        }
    }
    for suffix in ["ing", "ers", "ies", "ied", "est", "ed", "er", "es", "ly", "s"] {
        if let Some(stem) = lower.strip_suffix(suffix) {
            if stem.len() >= 3 {
                if dict::contains_english_lower(stem) {
                    return true;
                }
                if matches!(suffix, "ing" | "ed" | "er" | "est") {
                    let bytes = stem.as_bytes();
                    if bytes.len() >= 4 && bytes[bytes.len() - 1] == bytes[bytes.len() - 2] {
                        if dict::contains_english_lower(&stem[..stem.len() - 1]) {
                            return true;
                        }
                    }
                }
                if matches!(suffix, "ies" | "ied") {
                    let with_y = format!("{stem}y");
                    if dict::contains_english_lower(&with_y) {
                        return true;
                    }
                }
            }
            if stem.len() >= 2 && matches!(suffix, "ing" | "ed" | "er" | "est") {
                let with_e = format!("{stem}e");
                if dict::contains_english_lower(&with_e) {
                    return true;
                }
            }
        }
    }
    false
}

pub fn is_known_thai_compound(word: &str) -> bool {
    let word = word.trim();
    if word.is_empty() {
        return false;
    }
    let mut encoded = [0u8; 96];
    let Some(n) = dict::encode_thai(word, &mut encoded) else {
        return false;
    };
    if dict::contains_thai_encoded(&encoded[..n]) {
        return true;
    }
    let mut dp = [false; 97];
    dp[0] = true;
    for i in 0..n {
        if !dp[i] {
            continue;
        }
        let max_end = n.min(i + 18);
        for end in (i + 2)..=max_end {
            if dict::contains_thai_encoded(&encoded[i..end]) {
                dp[end] = true;
            }
        }
    }
    dp[n]
}

fn is_known_thai_prefix(word: &str) -> bool {
    let mut encoded = [0u8; 96];
    let Some(n) = dict::encode_thai(word, &mut encoded) else {
        return false;
    };
    if dict::has_thai_prefix_encoded(&encoded[..n]) || is_known_thai_compound(word) {
        return true;
    }
    // Check if word starts with a known Thai word followed by a valid Thai prefix
    let max_head = n.saturating_sub(1).min(16);
    for split in 2..=max_head {
        if dict::contains_thai_encoded(&encoded[..split]) {
            let tail = &encoded[split..n];
            if dict::has_thai_prefix_encoded(tail) {
                return true;
            }
        }
    }
    false
}

fn is_known_english_prefix(word: &str) -> bool {
    if !word.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let lower = word.to_ascii_lowercase();
    dict::has_english_prefix_lower(&lower) || is_known_english_fast(&lower)
}

fn has_thai_syllable_nucleus(th: &str) -> bool {
    if dict::contains_thai(th) {
        return true;
    }
    th.chars().any(|c| {
        is_pre_vowel(c)
            || is_upper_lower_vowel(c)
            || is_tone(c)
            || matches!(c, 'ะ' | 'า' | 'ำ' | '็' | '์' | 'ฤ' | 'ฦ' | 'อ' | 'ว')
    })
}

fn looks_like_code_or_url(raw: &str) -> bool {
    let raw = raw.trim();
    if raw.contains("://")
        || raw.starts_with("www.")
        || raw.contains('@')
        || raw.contains("..")
        || raw.contains("./")
        || raw.contains('\\')
        || raw.contains("--")
        || raw.contains('_')
    {
        return true;
    }
    if (raw.starts_with('-') || raw.starts_with('/'))
        && raw[1..].chars().all(|c| c.is_ascii_alphanumeric())
    {
        return true;
    }
    // Guard kebab-case, slash paths, key=value, and English words with trailing delimiters
    // (e.g. "application-", "content-type", "path/to", "color=red", "host:8080").
    if raw.contains(['-', '/', '=', ':']) {
        let stripped = raw.trim_end_matches(['-', '/', '=', ':', ';', ',', '.', '!', '?']);
        if stripped.len() >= 2 && stripped != raw && is_known_english_fast(stripped) {
            return true;
        }
        if raw
            .split(['-', '/', '=', ':'])
            .any(|seg| seg.len() >= 3 && is_known_english_fast(seg))
        {
            return true;
        }
    }
    if let Some((_, ext)) = raw.rsplit_once('.') {
        let ext_lower = ext.to_ascii_lowercase();
        if matches!(
            ext_lower.as_str(),
            "com" | "net" | "org" | "co" | "th" | "io" | "ai" | "dev" | "app" | "gg" | "me"
                | "edu" | "gov" | "exe" | "dll" | "bat" | "cmd" | "ps1" | "sh" | "txt" | "log"
                | "md" | "csv" | "json" | "xml" | "yml" | "yaml" | "toml" | "ini" | "cfg"
                | "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "html" | "htm" | "css" | "sql"
                | "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "pdf" | "doc"
                | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "zip" | "rar" | "7z" | "mp3" | "mp4"
        ) {
            return true;
        }
    }
    false
}

fn has_layout_non_alpha_key(raw: &str, layout: &LayoutTable) -> bool {
    raw.chars()
        .any(|c| layout.maps_non_alpha_to_thai_letter(c))
}

fn has_ascii_vowel(raw: &str) -> bool {
    raw.chars()
        .any(|c| matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u'))
}

fn preserve_edges(original: &str, converted_full: &str) -> String {
    let _ = original;
    converted_full.to_owned()
}

pub fn detect_boundary_for_layout(
    text: &str,
    layout: &LayoutTable,
) -> Option<(String, Target, i32)> {
    let (converted_full, target) = layout.convert(text)?;
    let core = text.trim();
    let converted = converted_full.trim();
    if core.chars().count() < 2 {
        return None;
    }
    match target {
        Target::English => {
            let clean_en = converted.trim_end_matches(['.', ',', '!', '?', ';', ':']);
            lexical(clean_en, Target::English)?;
            if !is_known_english_fast(clean_en) {
                return None;
            }
            if is_known_thai_compound(core) {
                return None;
            }
            Some((preserve_edges(text, &converted_full), Target::English, 100))
        }
        Target::Thai => {
            if looks_like_code_or_url(core) || is_known_english_fast(core) {
                return None;
            }
            let stripped_punct = core.trim_end_matches([';', ',', '.', '\'', '-', '/', '=', ':', '!', '?']);
            if !stripped_punct.is_empty()
                && stripped_punct != core
                && is_known_english_fast(stripped_punct)
            {
                return None;
            }
            if !is_valid_thai_orthography(converted, true) || !has_thai_syllable_nucleus(converted)
            {
                return None;
            }
            let non_alpha = has_layout_non_alpha_key(core, layout);
            if is_known_thai_compound(converted) {
                if !non_alpha && has_ascii_vowel(core) && core.chars().count() <= 3 {
                    return None;
                }
                return Some((preserve_edges(text, &converted_full), Target::Thai, 100));
            }
            None
        }
    }
}

pub fn detect_live_for_layout(word: &str, layout: &LayoutTable) -> Option<(String, Target, i32)> {
    if word.is_empty() || word.chars().any(char::is_whitespace) {
        return None;
    }
    let char_len = word.chars().count();
    if char_len < 4 {
        return None;
    }
    let (converted, target) = layout.convert(word)?;
    match target {
        Target::English => {
            if !converted.chars().all(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            if !is_known_english_fast(&converted) {
                return None;
            }
            if is_known_thai_prefix(word) {
                return None;
            }
            if is_valid_thai_orthography(word, false) && char_len < 5 {
                return None;
            }
            Some((converted, Target::English, 100))
        }
        Target::Thai => {
            if looks_like_code_or_url(word) || is_known_english_fast(word) {
                return None;
            }
            let non_alpha = has_layout_non_alpha_key(word, layout);
            if !non_alpha && is_known_english_prefix(word) {
                return None;
            }
            let stripped_punct = word.trim_end_matches([';', ',', '.', '\'', '-', '/', '=', ':', '!', '?']);
            if !stripped_punct.is_empty()
                && stripped_punct != word
                && is_known_english_fast(stripped_punct)
            {
                return None;
            }
            if !is_valid_thai_orthography(&converted, true)
                || !has_thai_syllable_nucleus(&converted)
            {
                return None;
            }
            if is_known_thai_compound(&converted) {
                return Some((converted, Target::Thai, 100));
            }
            // Mid-typing early switch ONLY when the converted text is a real prefix of a known
            // Thai word (e.g. "l;ylf" -> "สวัสด" prefix of "สวัสดี"), never blind gibberish.
            if converted.chars().count() >= 5
                && (non_alpha || !has_ascii_vowel(word))
                && dict::has_thai_prefix(&converted)
            {
                return Some((converted, Target::Thai, 60));
            }
            None
        }
    }
}

pub fn detect_boundary_multi<'a>(
    text: &str,
    layouts: &'a [LayoutTable],
) -> Option<(String, Target, &'a LayoutTable)> {
    let mut best: Option<(String, Target, &'a LayoutTable, i32)> = None;
    for (idx, layout) in layouts.iter().enumerate() {
        if let Some((repl, tgt, base_score)) = detect_boundary_for_layout(text, layout) {
            let score = base_score + if idx == 0 { 10 } else { 0 };
            if best.as_ref().is_none_or(|b| score > b.3) {
                best = Some((repl, tgt, layout, score));
            }
        }
    }
    best.map(|(r, t, l, _)| (r, t, l))
}

pub fn detect_live_multi<'a>(
    word: &str,
    layouts: &'a [LayoutTable],
) -> Option<(String, Target, &'a LayoutTable)> {
    let mut best: Option<(String, Target, &'a LayoutTable, i32)> = None;
    for (idx, layout) in layouts.iter().enumerate() {
        if let Some((repl, tgt, base_score)) = detect_live_for_layout(word, layout) {
            let score = base_score + if idx == 0 { 10 } else { 0 };
            if best.as_ref().is_none_or(|b| score > b.3) {
                best = Some((repl, tgt, layout, score));
            }
        }
    }
    best.map(|(r, t, l, _)| (r, t, l))
}

fn detect_attached_suffix<'t, 'l>(
    text: &'t str,
    layouts: &'l [LayoutTable],
    live: bool,
) -> Option<(&'t str, String, Target, &'l LayoutTable)> {
    let core = text.trim_end_matches(' ');
    let min_suffix = if live { 4 } else { 3 };
    let boundaries: Vec<usize> = core.char_indices().map(|(i, _)| i).collect();
    let total_chars = boundaries.len();
    if total_chars < 2 + min_suffix {
        return None;
    }

    let all_thai = core.chars().all(|c| ('\u{0e00}'..='\u{0e7f}').contains(&c));
    if all_thai {
        if if live {
            is_known_thai_prefix(core)
        } else {
            is_known_thai_compound(core)
        } {
            return None;
        }
        // Try longest valid Thai prefix first so we never slice inside a real Thai word.
        for split_idx in (2..=total_chars - min_suffix).rev() {
            let byte_pos = boundaries[split_idx];
            let prefix = &core[..byte_pos];
            if !is_known_thai_compound(prefix) {
                continue;
            }
            let suffix_full = &text[byte_pos..];
            let candidate = if live {
                detect_live_multi(suffix_full, layouts)
            } else {
                detect_boundary_multi(suffix_full, layouts)
            };
            if let Some((repl, Target::English, matched)) = candidate {
                return Some((suffix_full, repl, Target::English, matched));
            }
        }
        return None;
    }

    if looks_like_code_or_url(core) || is_known_english_prefix(core) {
        return None;
    }
    if core.chars().any(|c| ('\u{0e00}'..='\u{0e7f}').contains(&c)) {
        return None;
    }

    for split_idx in (2..=total_chars - min_suffix).rev() {
        let byte_pos = boundaries[split_idx];
        let prefix = &core[..byte_pos];
        if !prefix.bytes().all(|b| b.is_ascii_alphabetic()) || !is_known_english_fast(prefix) {
            continue;
        }
        let suffix_full = &text[byte_pos..];
        let mut best: Option<(String, &'l LayoutTable, i32)> = None;
        for (idx, layout) in layouts.iter().enumerate() {
            let hit = if live {
                detect_live_for_layout(suffix_full, layout)
            } else {
                detect_boundary_for_layout(suffix_full, layout)
            };
            // Require high-confidence known Thai word (score >= 100) for attached EN+TH split
            if let Some((repl, Target::Thai, base_score)) = hit {
                if base_score >= 100 {
                    let score = base_score + if idx == 0 { 10 } else { 0 };
                    if best.as_ref().is_none_or(|b| score > b.2) {
                        best = Some((repl, layout, score));
                    }
                }
            }
        }
        if let Some((repl, matched, _)) = best {
            return Some((suffix_full, repl, Target::Thai, matched));
        }
    }
    None
}

/// Detects either a full mistyped word or an unspaced wrong-layout suffix attached to a valid word
/// (e.g. "ส่งดรสำ" -> suffix "ดรสำ" => "file", "hello8iy[" -> suffix "8iy[" => "ครับ").
pub fn detect_boundary_suffix_multi<'t, 'l>(
    text: &'t str,
    layouts: &'l [LayoutTable],
) -> Option<(&'t str, String, Target, &'l LayoutTable)> {
    if let Some((repl, tgt, layout)) = detect_boundary_multi(text, layouts) {
        return Some((text, repl, tgt, layout));
    }
    detect_attached_suffix(text, layouts, false)
}

/// Live mid-typing equivalent of `detect_boundary_suffix_multi`.
pub fn detect_live_suffix_multi<'t, 'l>(
    word: &'t str,
    layouts: &'l [LayoutTable],
) -> Option<(&'t str, String, Target, &'l LayoutTable)> {
    if let Some((repl, tgt, layout)) = detect_live_multi(word, layouts) {
        return Some((word, repl, tgt, layout));
    }
    detect_attached_suffix(word, layouts, true)
}

pub fn manual_english_phrase<'a>(
    context: &'a str,
    layouts: &[LayoutTable],
    all_thai_layouts: bool,
) -> Option<(&'a str, String, LayoutTable)> {
    let before = context.trim_end_matches(' ');
    let builtins = [
        LayoutTable::kedmanee(),
        LayoutTable::pattachote(),
        LayoutTable::manoonchai(),
    ];
    let extra = if all_thai_layouts { &builtins[..] } else { &[] };
    let mut best: Option<(&str, String, LayoutTable)> = None;
    for layout in layouts.iter().chain(extra) {
        let mut start = before.len();
        let mut count = 0;
        for word in before.rsplit(' ') {
            if word.is_empty() || is_known_thai_compound(word) {
                break;
            }
            let Some((converted, Target::English)) = layout.convert(word) else {
                break;
            };
            if !converted.bytes().all(|b| b.is_ascii_alphabetic())
                || !is_known_english_fast(&converted)
            {
                break;
            }
            count += 1;
            start -= word.len();
            if start > 0 {
                start -= 1; // Keep the space that can share a grapheme with a leading Thai mark.
            }
        }
        let span = &context[start..];
        if count >= 2
            && best.as_ref().is_none_or(|(previous, _, _)| span.len() > previous.len())
        {
            let (replacement, _) = layout.convert(span)?;
            best = Some((span, replacement, layout.clone()));
        }
    }
    best
}

/// Smart manual conversion: uses primary layout(s), and in Auto mode also recognizes known words
/// typed on Kedmanee, Pattachote, or Manoonchai even if only one layout is installed locally!
pub fn convert_manual_smart(
    text: &str,
    primary_layouts: &[LayoutTable],
    auto_detect_all_thai: bool,
) -> Option<(String, Target, LayoutTable)> {
    let score_candidate = |conv: &str, tgt: Target| -> i32 {
        let words: Vec<&str> = conv.split_whitespace().collect();
        if words.is_empty() {
            return 0;
        }
        let known_count = words
            .iter()
            .filter(|w| match tgt {
                Target::Thai => is_known_thai_compound(w),
                Target::English => is_known_english_fast(w),
            })
            .count();
        if known_count == words.len() {
            100
        } else if known_count > 0 {
            75
        } else if tgt == Target::Thai && words.iter().all(|w| is_valid_thai_orthography(w, true)) {
            30
        } else {
            10
        }
    };

    let mut best: Option<(String, Target, LayoutTable, i32)> = None;
    for (idx, layout) in primary_layouts.iter().enumerate() {
        if let Some((conv, tgt)) = layout.convert(text) {
            let s = score_candidate(&conv, tgt) + if idx == 0 { 15 } else { 0 };
            if best.as_ref().is_none_or(|b| s > b.3) {
                best = Some((conv, tgt, layout.clone(), s));
            }
        }
    }

    if auto_detect_all_thai && best.as_ref().is_none_or(|b| b.3 < 90) {
        for builtin in [
            LayoutTable::kedmanee(),
            LayoutTable::pattachote(),
            LayoutTable::manoonchai(),
        ] {
            if let Some((conv, tgt)) = builtin.convert(text) {
                let s = score_candidate(&conv, tgt);
                if s >= 100 && best.as_ref().is_none_or(|b| s > b.3) {
                    best = Some((conv, tgt, builtin, s));
                }
            }
        }
    }

    if let Some((conv, tgt, layout, _)) = best {
        return Some((conv, tgt, layout));
    }
    let fallback = primary_layouts
        .first()
        .cloned()
        .unwrap_or_else(LayoutTable::kedmanee);
    fallback.convert(text).map(|(c, t)| (c, t, fallback))
}

#[cfg(test)]
pub fn detect_boundary_fast(text: &str) -> Option<(String, Target)> {
    detect_boundary_for_layout(text, &LayoutTable::kedmanee()).map(|(r, t, _)| (r, t))
}

#[cfg(test)]
pub fn detect_live_fast(word: &str) -> Option<(String, Target)> {
    detect_live_for_layout(word, &LayoutTable::kedmanee()).map(|(r, t, _)| (r, t))
}

pub struct Detector {
    thai: Option<ISpellChecker>,
    english: Option<ISpellChecker>,
}

impl Detector {
    #[cfg(test)]
    pub unsafe fn replacement(&self, text: &str, automatic: bool) -> Option<(String, Target)> {
        self.replacement_with_layouts(text, automatic, &[LayoutTable::kedmanee()])
            .map(|(r, t, _)| (r, t))
    }

    pub unsafe fn replacement_with_layouts(
        &self,
        text: &str,
        automatic: bool,
        layouts: &[LayoutTable],
    ) -> Option<(String, Target, LayoutTable)> {
        if !automatic {
            return convert_manual_smart(text, layouts, true);
        }
        if let Some((repl, target, matched)) = detect_boundary_multi(text, layouts) {
            if target == Target::Thai {
                let core = text.trim();
                if core.chars().all(|c| c.is_ascii_alphabetic())
                    && self.spellcheck_known(core, Target::English) == Some(true)
                {
                    return None;
                }
            }
            return Some((repl, target, matched.clone()));
        }
        for layout in layouts {
            let Some(result) = layout.convert(text) else {
                continue;
            };
            let source = if result.1 == Target::Thai {
                Target::English
            } else {
                Target::Thai
            };
            let raw_trimmed = text.trim();
            let conv_trimmed = result.0.trim();
            if source == Target::English && looks_like_code_or_url(raw_trimmed) {
                continue;
            }
            if self.known(raw_trimmed, source) == Some(false)
                && self.known(conv_trimmed, result.1) == Some(true)
            {
                return Some((result.0, result.1, layout.clone()));
            }
        }
        None
    }

    pub unsafe fn new() -> Self {
        let factory: Option<ISpellCheckerFactory> =
            CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER).ok();
        Self {
            thai: factory
                .as_ref()
                .and_then(|f| f.CreateSpellChecker(w!("th-TH")).ok()),
            english: factory
                .as_ref()
                .and_then(|f| f.CreateSpellChecker(w!("en-US")).ok()),
        }
    }

    unsafe fn spellcheck_known(&self, word: &str, language: Target) -> Option<bool> {
        let checker = match language {
            Target::Thai => &self.thai,
            Target::English => &self.english,
        }
        .as_ref()?;
        let wide: Vec<u16> = word.encode_utf16().chain(Some(0)).collect();
        let errors = checker.Check(PCWSTR(wide.as_ptr())).ok()?;
        let mut error = None;
        errors.Next(&mut error).ok().ok()?;
        Some(error.is_none())
    }

    unsafe fn known(&self, word: &str, language: Target) -> Option<bool> {
        let Some(word) = lexical(word, language) else {
            return Some(false);
        };
        match language {
            Target::Thai => {
                if is_known_thai_compound(word) {
                    return Some(true);
                }
            }
            Target::English => {
                if is_known_english_fast(word) {
                    return Some(true);
                }
            }
        }
        self.spellcheck_known(word, language)
    }

    pub unsafe fn suspicious_with_layouts(
        &self,
        word: &str,
        layouts: &[LayoutTable],
    ) -> Option<(String, Target, bool)> {
        if let Some((repl, tgt, _)) = detect_boundary_multi(word, layouts)
            .or_else(|| detect_live_multi(word.trim(), layouts))
        {
            return Some((repl, tgt, true));
        }
        for layout in layouts {
            if let Some((replacement, target)) = layout.convert(word) {
                if suspicious(word, &replacement, target, |w, lang| self.known(w, lang)) {
                    return Some((replacement, target, true));
                }
            }
        }
        let first = layouts.first()?;
        let (replacement, target) = first.convert(word)?;
        Some((replacement, target, false))
    }
}

fn suspicious(
    word: &str,
    replacement: &str,
    target: Target,
    known: impl Fn(&str, Target) -> Option<bool>,
) -> bool {
    let source = match target {
        Target::Thai => Target::English,
        Target::English => Target::Thai,
    };
    known(word, source) != Some(true) && known(replacement, target) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::convert;

    #[test]
    fn manual_phrase_preserves_known_thai_and_spaces() {
        let layouts = [LayoutTable::kedmanee()];
        let (span, replacement, _) =
            manual_english_phrase("สวัสดี ทั ืฟทำ รห ", &layouts, false).unwrap();
        assert_eq!(span, " ทั ืฟทำ รห ");
        assert_eq!(replacement, " my name is ");
        assert!(manual_english_phrase("Hello รห", &layouts, false).is_none());
    }

    #[test]
    fn manual_is_not_dictionary_gated_and_auto_keeps_the_delimiter() {
        let detector = Detector {
            thai: None,
            english: None,
        };
        unsafe {
            assert!(detector.replacement("hello", false).is_some());
            assert!(detector.replacement("unknownname", false).is_some());
            assert!(detector.replacement("hello ", true).is_none());
            assert_eq!(
                detector.replacement("c]h; ", true),
                Some(("แล้ว ".into(), Target::Thai))
            );
            assert!(detector.replacement("dki ", true).is_none());
            assert_eq!(
                detector
                    .replacement(&"a".repeat(512), false)
                    .unwrap()
                    .0
                    .chars()
                    .count(),
                512
            );
        }
    }

    #[test]
    fn boundary_and_live_detect_pimtook_examples_and_thai_sentences() {
        // PimTook screenshot examples
        assert_eq!(
            detect_live_fast("mflv["),
            Some(("ทดสอบ".into(), Target::Thai))
        );
        assert_eq!(
            detect_live_fast("ะำหะ"),
            Some(("test".into(), Target::English))
        );
        assert_eq!(
            detect_live_fast("l;ylfu"),
            Some(("สวัสดี".into(), Target::Thai))
        );
        assert_eq!(
            detect_live_fast("็ำสสน"),
            Some(("Hello".into(), Target::English))
        );
        assert_eq!(
            detect_live_fast("้ำสสน"),
            Some(("hello".into(), Target::English))
        );
        // Unspaced Thai compounds and sentences
        assert_eq!(
            detect_live_fast("l;ylfu8iy["),
            Some(("สวัสดีครับ".into(), Target::Thai))
        );
        assert_eq!(
            detect_boundary_fast("ไนพสก "),
            Some(("world ".into(), Target::English))
        );
        assert_eq!(
            detect_boundary_fast("ไรืกนไห "),
            Some(("windows ".into(), Target::English))
        );
        assert_eq!(
            detect_boundary_fast("wfh "),
            Some(("ได้ ".into(), Target::Thai))
        );
        assert_eq!(
            detect_boundary_fast("8iy[ "),
            Some(("ครับ ".into(), Target::Thai))
        );
    }

    #[test]
    fn ambiguous_collisions_code_and_urls_never_false_trigger() {
        for safe in [
            "me ",
            "ทำ ",
            "ok ",
            "นา ",
            "id ",
            "รก ",
            "go; ",
            "do; ",
            "return; ",
            "https://google.com ",
            "www.test.co.th ",
            "user@example.com ",
            "snake_case ",
            "--help ",
            "-rf ",
            "file.exe ",
            "script.py ",
            "asdf ",
            "http ",
            "json ",
            "rust ",
            "thaiflip ",
            "chatchai ",
        ] {
            assert_eq!(detect_boundary_fast(safe), None, "boundary: {safe}");
            assert_eq!(detect_live_fast(safe.trim()), None, "live: {safe}");
        }
    }

    fn basic(word: &str, language: Target) -> Option<bool> {
        let Some(word) = lexical(word, language) else {
            return Some(false);
        };
        match language {
            Target::Thai => is_known_thai_compound(word).then_some(true),
            Target::English => is_known_english_fast(word).then_some(true),
        }
    }

    #[test]
    fn warns_for_known_corrections_without_flagging_normal_words() {
        for (word, expected) in [
            ("c]h;", true),
            ("้ำสสน", true),
            ("hello", false),
            ("แล้ว", false),
            ("unknownname", false),
        ] {
            let (replacement, target) = convert(word).unwrap();
            assert_eq!(
                suspicious(word, &replacement, target, basic),
                expected,
                "{word}"
            );
        }
    }

    #[test]
    fn dictionary_failure_does_not_claim_a_typo() {
        assert!(!suspicious("something", "ทดสอบ", Target::Thai, |_, _| None));
        assert_eq!(lexical("c]h;", Target::English), None);
        assert_eq!(lexical("้ำสสน", Target::Thai), None);
        assert_eq!(lexical("hello!", Target::English), Some("hello"));
    }

    #[test]
    fn multi_layout_auto_detects_kedmanee_pattachote_and_manoonchai() {
        let mut ked = LayoutTable::kedmanee();
        ked.hkl = 101;
        let mut pat = LayoutTable::pattachote();
        pat.hkl = 102;
        let mut man = LayoutTable::manoonchai();
        man.hkl = 103;
        let all = [ked.clone(), pat.clone(), man.clone()];

        // Live mid-typing picks the exact Thai layout that produces a real Thai/English word!
        let (r1, t1, l1) = detect_live_multi("l;ylfu", &all).unwrap();
        assert_eq!((r1.as_str(), t1, l1.hkl), ("สวัสดี", Target::Thai, 101));

        let (r2, t2, l2) = detect_live_multi("mogmuh", &all).unwrap();
        assert_eq!((r2.as_str(), t2, l2.hkl), ("สวัสดี", Target::Thai, 102));

        let (r3, t3, l3) = detect_live_multi("t;ut,m", &all).unwrap();
        assert_eq!((r3.as_str(), t3, l3.hkl), ("สวัสดี", Target::Thai, 103));

        // TH -> EN on Pattachote & Manoonchai
        let (r4, t4, l4) = detect_live_multi("ียเเว", std::slice::from_ref(&pat)).unwrap();
        assert_eq!((r4.as_str(), t4, l4.hkl), ("hello", Target::English, 102));

        let (r5, t5, l5) = detect_live_multi("อห้้ิ", std::slice::from_ref(&man)).unwrap();
        assert_eq!((r5.as_str(), t5, l5.hkl), ("hello", Target::English, 103));

        // Cross-layout smart manual conversion even when only Kedmanee is installed!
        let (m1, mt1, ml1) = convert_manual_smart("t;ut,m", &[ked.clone()], true).unwrap();
        assert_eq!((m1.as_str(), mt1, ml1.name), ("สวัสดี", Target::Thai, "มนูญชัย (Manoonchai)"));

        let (m2, mt2, ml2) = convert_manual_smart("ียเเว", &[ked], true).unwrap();
        assert_eq!((m2.as_str(), mt2, ml2.name), ("hello", Target::English, "ปัตตะโชติ (Pattachote)"));
    }

    #[test]
    fn expanded_embedded_dictionary_detects_rich_thai_and_english_without_collisions() {
        let ked = LayoutTable::kedmanee();

        // Rich Thai words beyond the original 500-word list (converted to wrong EN keys -> must detect Thai)
        for thai in [
            "กะเพรา",
            "ก๋วยเตี๋ยว",
            "เดลิเวอรี่",
            "พร้อมเพย์",
            "ประสิทธิภาพ",
            "เทคโนโลยี",
            "ธรรมชาติ",
            "จักรยาน",
            "ความรับผิดชอบ",
            "สวัสดีตอนเช้า",
        ] {
            let (wrong_en, tgt) = ked.convert(thai).expect("convert TH->EN");
            assert_eq!(tgt, Target::English);
            assert_eq!(
                detect_live_fast(&wrong_en),
                Some((thai.into(), Target::Thai)),
                "live TH failed for {thai} (keys: {wrong_en})"
            );
            let with_space = format!("{wrong_en} ");
            assert_eq!(
                detect_boundary_fast(&with_space),
                Some((format!("{thai} "), Target::Thai)),
                "boundary TH failed for {thai} (keys: {wrong_en})"
            );
        }

        // Rich English words & inflections (converted to wrong TH keys -> must detect English)
        for eng in [
            "algorithm",
            "architecture",
            "keyboard",
            "strawberry",
            "dictionary",
            "bluetooth",
            "chocolate",
            "pineapple",
            "cancelled",
            "colour",
            "chatting",
            "hello",
            "world",
            "windows",
            "computer",
            "software",
            "program",
            "function",
            "message",
            "project",
            "system",
            "network",
            "server",
            "client",
            "browser",
            "update",
            "download",
            "upload",
            "install",
            "default",
            "account",
            "profile",
            "search",
            "create",
            "delete",
            "change",
            "return",
            "import",
            "export",
            "string",
            "number",
            "object",
            "button",
            "screen",
            "mobile",
            "market",
            "office",
            "friend",
            "family",
            "school",
            "people",
            "before",
            "should",
            "always",
            "really",
            "please",
            "thanks",
            "sorry",
            "google",
            "github",
            "python",
            "docker",
            "chrome",
            "discord",
            "youtube",
        ] {
            let (wrong_th, tgt) = ked.convert(eng).expect("convert EN->TH");
            assert_eq!(tgt, Target::Thai);
            assert_eq!(
                detect_live_fast(&wrong_th),
                Some((eng.into(), Target::English)),
                "live EN failed for {eng} (keys: {wrong_th})"
            );
            let with_space = format!("{wrong_th} ");
            assert_eq!(
                detect_boundary_fast(&with_space),
                Some((format!("{eng} "), Target::English)),
                "boundary EN failed for {eng} (keys: {wrong_th})"
            );
        }
    }

    #[test]
    fn unspaced_attached_thai_and_english_preserves_prefix_word() {
        let layouts = [LayoutTable::kedmanee()];

        // Valid Thai + mistyped English without Space: only suffix is converted!
        let (span1, repl1, tgt1, _) = detect_live_suffix_multi("ส่งะำหะ", &layouts).unwrap();
        assert_eq!((span1, repl1.as_str(), tgt1), ("ะำหะ", "test", Target::English));

        let (span1b, repl1b, tgt1b, _) = detect_boundary_suffix_multi("ส่งดรสำ ", &layouts).unwrap();
        assert_eq!((span1b, repl1b.as_str(), tgt1b), ("ดรสำ ", "file ", Target::English));

        let (span2, repl2, tgt2, _) = detect_live_suffix_multi("สวัสดี้ำสสน", &layouts).unwrap();
        assert_eq!((span2, repl2.as_str(), tgt2), ("้ำสสน", "hello", Target::English));

        let (span3, repl3, tgt3, _) = detect_boundary_suffix_multi("ไปไำิ ", &layouts).unwrap();
        assert_eq!((span3, repl3.as_str(), tgt3), ("ไำิ ", "web ", Target::English));

        // Valid English + mistyped Thai without Space: only suffix is converted!
        let (span4, repl4, tgt4, _) = detect_live_suffix_multi("hello8iy[", &layouts).unwrap();
        assert_eq!((span4, repl4.as_str(), tgt4), ("8iy[", "ครับ", Target::Thai));

        let (span5, repl5, tgt5, _) = detect_live_suffix_multi("testmflv[", &layouts).unwrap();
        assert_eq!((span5, repl5.as_str(), tgt5), ("mflv[", "ทดสอบ", Target::Thai));

        // Valid compounds / camelCase / pure Thai sentences must NEVER false-split!
        for safe in [
            "สวัสดีครับ",
            "ความรับผิดชอบ",
            "helloworld",
            "filename",
            "thaiflip",
            "chatchai",
            "myvariable",
            "https://google.com",
        ] {
            assert!(
                detect_live_suffix_multi(safe, &layouts).is_none(),
                "live suffix false trigger: {safe}"
            );
            let spaced = format!("{safe} ");
            assert!(
                detect_boundary_suffix_multi(&spaced, &layouts).is_none(),
                "boundary suffix false trigger: {safe}"
            );
        }
    }

    #[test]
    fn hyphenated_and_delimited_english_never_turns_into_thai_gibberish() {
        let layouts = [LayoutTable::kedmanee()];

        // Regression: "application-" used to convert into "ฟยยสรแฟะรนืข" via blind score-50 heuristic
        for safe in [
            "application-",
            "application-json",
            "application/json",
            "content-type",
            "font-size",
            "data-",
            "code-",
            "file-",
            "font-",
            "color=",
            "color=red",
            "path/to",
            "api/v1",
            "key=value",
            "host:8080",
            "user-123",
            "item-2",
            "my-app",
            "go-",
            "application123",
            "hello!",
            "test?",
        ] {
            assert_eq!(detect_live_fast(safe), None, "live false trigger: {safe}");
            assert!(
                detect_live_suffix_multi(safe, &layouts).is_none(),
                "live suffix false trigger: {safe}"
            );
            let spaced = format!("{safe} ");
            assert_eq!(
                detect_boundary_fast(&spaced),
                None,
                "boundary false trigger: {safe}"
            );
            assert!(
                detect_boundary_suffix_multi(&spaced, &layouts).is_none(),
                "boundary suffix false trigger: {safe}"
            );
        }

        // Real Thai words using '-', '/', '=', ':' on Kedmanee must still convert cleanly!
        // (Note: leading '/' + pure ASCII like "/kd" or "/o" is intentionally reserved for slash commands.)
        for (wrong_en, expected_th, check_live) in [
            ("g-hk", "เข้า", true),
            ("-v'", "ของ", false),
            ("-v[86I", "ขอบคุณ", true),
            ("g-upo", "เขียน", true),
            ("=j;p", "ช่วย", true),
            ("=v[", "ชอบ", false),
            ("g=hk", "เช้า", true),
            (":nhv", "ซื้อ", true),
            ("8;k,/yo", "ความฝัน", true),
            ("dkca", "กาแฟ", true),
            ("i5wa", "รถไฟ", true),
        ] {
            if check_live {
                assert_eq!(
                    detect_live_fast(wrong_en),
                    Some((expected_th.into(), Target::Thai)),
                    "live TH broken for {expected_th} ({wrong_en})"
                );
            }
            let spaced = format!("{wrong_en} ");
            assert_eq!(
                detect_boundary_fast(&spaced),
                Some((format!("{expected_th} "), Target::Thai)),
                "boundary TH broken for {expected_th} ({wrong_en})"
            );
        }
    }
}

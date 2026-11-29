use crate::{
    convert::ThaiLayout,
    input::{KeyEngine, Shortcut},
    storage::write_atomic,
};
use std::{
    fs::File,
    io::{self, Read},
    path::PathBuf,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub auto: bool,
    pub auto_live: bool,
    pub show_hints: bool,
    pub thai_layout: ThaiLayout,
    pub shortcut: Shortcut,
    pub hint_seconds: u32,
    path: PathBuf,
}

pub struct Runtime {
    pub preferences: Preferences,
    pub keys: KeyEngine,
}

impl Runtime {
    pub fn new(preferences: Preferences) -> Self {
        let mut keys = KeyEngine::new(preferences.shortcut);
        keys.set_auto_modes(preferences.auto, preferences.auto_live);
        keys.set_layout_mode(preferences.thai_layout);
        Self { keys, preferences }
    }
}

impl Preferences {
    pub const HINT_DURATIONS: [u32; 7] = [1, 2, 3, 5, 10, 15, 30];

    pub fn load(path: PathBuf) -> io::Result<Self> {
        let mut text = String::new();
        match File::open(&path) {
            Ok(file) => {
                file.take(4097).read_to_string(&mut text)?;
                if text.len() > 4096 {
                    return Err(invalid());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Self::parse(path, &text)
    }

    fn parse_bool(value: &str) -> io::Result<bool> {
        match value.trim() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(invalid()),
        }
    }

    fn parse(path: PathBuf, text: &str) -> io::Result<Self> {
        let has_content = text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .any(|s| !s.is_empty() && !s.starts_with('#'));
        let mut result = Self {
            auto: !has_content,
            auto_live: !has_content,
            show_hints: true,
            thai_layout: ThaiLayout::Auto,
            shortcut: Shortcut::Double(164),
            hint_seconds: 3,
            path,
        };
        let mut seen = std::collections::HashSet::new();
        for line in text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            let (key, value) = line.split_once('=').ok_or_else(invalid)?;
            if !seen.insert(key.trim()) {
                return Err(invalid());
            }
            match key.trim() {
                "auto" => result.auto = Self::parse_bool(value)?,
                "auto_live" => result.auto_live = Self::parse_bool(value)?,
                "show_hints" => result.show_hints = Self::parse_bool(value)?,
                "thai_layout" => {
                    result.thai_layout = ThaiLayout::parse(value).ok_or_else(invalid)?
                }
                "shortcut" => {
                    result.shortcut = Shortcut::parse(value.trim()).ok_or_else(invalid)?
                }
                "hint_seconds" => {
                    result.hint_seconds = value.trim().parse().map_err(|_| invalid())?;
                    if !Self::HINT_DURATIONS.contains(&result.hint_seconds) {
                        return Err(invalid());
                    }
                }
                _ => return Err(invalid()),
            }
        }
        Ok(result)
    }

    pub fn save(&self) -> io::Result<()> {
        if !self.shortcut.valid() || !Self::HINT_DURATIONS.contains(&self.hint_seconds) {
            return Err(invalid());
        }
        write_atomic(
            &self.path,
            &format!(
                "# ThaiFlip preferences\nauto={}\nauto_live={}\nshow_hints={}\nthai_layout={}\nshortcut={}\nhint_seconds={}\n",
                self.auto,
                self.auto_live,
                self.show_hints,
                self.thai_layout.encode(),
                self.shortcut.encode(),
                self.hint_seconds
            ),
        )
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid settings.ini: check auto, auto_live, show_hints, thai_layout, shortcut, and hint_seconds",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_legacy_ini_and_validation_work_cleanly() {
        let fresh = Preferences::parse(PathBuf::new(), "").unwrap();
        assert!(fresh.auto);
        assert!(fresh.auto_live);
        assert!(fresh.show_hints);
        assert_eq!(fresh.thai_layout, ThaiLayout::Auto);
        assert_eq!(fresh.hint_seconds, 3);
        assert_eq!(fresh.shortcut, Shortcut::Double(164));

        let legacy = Preferences::parse(PathBuf::new(), "shortcut=single:164").unwrap();
        assert!(!legacy.auto);
        assert!(!legacy.auto_live);
        assert_eq!(legacy.thai_layout, ThaiLayout::Auto);
        assert_eq!(legacy.shortcut, Shortcut::Single(164));

        let full = Preferences::parse(
            PathBuf::new(),
            "auto=true\nauto_live=true\nshow_hints=false\nthai_layout=manoonchai\nshortcut=chord:1:8\nhint_seconds=5",
        )
        .unwrap();
        assert!(full.auto);
        assert!(full.auto_live);
        assert!(!full.show_hints);
        assert_eq!(full.thai_layout, ThaiLayout::Manoonchai);
        assert_eq!(full.hint_seconds, 5);

        for text in [
            "auto=yes",
            "auto_live=maybe",
            "thai_layout=unknown",
            "auto=true\nauto=false",
            "shortcut=chord:4:9",
            "unknown=1",
            "hint_seconds=0",
            "hint_seconds=9999999999",
            "hint_seconds=bad",
        ] {
            assert!(Preferences::parse(PathBuf::new(), text).is_err(), "{text}");
        }
        for seconds in Preferences::HINT_DURATIONS {
            assert_eq!(
                Preferences::parse(PathBuf::new(), &format!("hint_seconds={seconds}"))
                    .unwrap()
                    .hint_seconds,
                seconds
            );
        }
    }
}

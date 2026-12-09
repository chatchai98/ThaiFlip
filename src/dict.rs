//! Zero-allocation, front-coded embedded Thai and English dictionaries.
//!
//! Compiled from `assets/dict/th_words.txt` and `assets/dict/en_words.txt` in `build.rs`
//! directly into `.rodata` (no runtime disk I/O, no heap allocation, O(log N) lookup).

const MAX_WORD_LEN: usize = 64;

static TH_DATA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/th_dict.bin"));
static TH_INDEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/th_dict.idx"));
static EN_DATA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/en_dict.bin"));
static EN_INDEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/en_dict.idx"));

struct FrontCodedDict {
    data: &'static [u8],
    index: &'static [u8],
}

static TH_DICT: FrontCodedDict = FrontCodedDict {
    data: TH_DATA,
    index: TH_INDEX,
};

static EN_DICT: FrontCodedDict = FrontCodedDict {
    data: EN_DATA,
    index: EN_INDEX,
};

impl FrontCodedDict {
    #[inline]
    fn num_blocks(&self) -> usize {
        self.index.len() / 4
    }

    #[inline]
    fn block_offset(&self, block: usize) -> usize {
        let i = block * 4;
        u32::from_le_bytes([
            self.index[i],
            self.index[i + 1],
            self.index[i + 2],
            self.index[i + 3],
        ]) as usize
    }

    #[inline]
    fn block_bounds(&self, block: usize) -> (usize, usize) {
        let start = self.block_offset(block);
        let end = if block + 1 < self.num_blocks() {
            self.block_offset(block + 1)
        } else {
            self.data.len()
        };
        (start, end)
    }

    #[inline]
    fn block_head(&self, block: usize) -> &'static [u8] {
        let start = self.block_offset(block);
        let len = self.data[start] as usize;
        &self.data[start + 1..start + 1 + len]
    }

    fn contains_bytes(&self, key: &[u8]) -> bool {
        let n = self.num_blocks();
        if n == 0 || key.is_empty() || key.len() > MAX_WORD_LEN {
            return false;
        }
        // Binary search the first block whose head > key.
        let mut lo = 0;
        let mut hi = n;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.block_head(mid).cmp(key) {
                std::cmp::Ordering::Equal => return true,
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        if lo == 0 {
            return false;
        }
        self.scan_block_contains(lo - 1, key)
    }

    fn scan_block_contains(&self, block: usize, key: &[u8]) -> bool {
        let (start, end) = self.block_bounds(block);
        let head_len = self.data[start] as usize;
        let mut cur = [0u8; MAX_WORD_LEN];
        cur[..head_len].copy_from_slice(&self.data[start + 1..start + 1 + head_len]);
        let mut pos = start + 1 + head_len;
        while pos < end {
            let shared = self.data[pos] as usize;
            let suf_len = self.data[pos + 1] as usize;
            let suf = &self.data[pos + 2..pos + 2 + suf_len];
            cur[shared..shared + suf_len].copy_from_slice(suf);
            let cur_len = shared + suf_len;
            pos += 2 + suf_len;
            match cur[..cur_len].cmp(key) {
                std::cmp::Ordering::Equal => return true,
                std::cmp::Ordering::Greater => return false,
                std::cmp::Ordering::Less => {}
            }
        }
        false
    }

    fn has_prefix_bytes(&self, prefix: &[u8]) -> bool {
        let n = self.num_blocks();
        if n == 0 || prefix.is_empty() || prefix.len() > MAX_WORD_LEN {
            return false;
        }
        // First block whose head > prefix.
        let mut lo = 0;
        let mut hi = n;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.block_head(mid) <= prefix {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo < n && self.block_head(lo).starts_with(prefix) {
            return true;
        }
        if lo == 0 {
            return false;
        }
        self.scan_block_prefix(lo - 1, prefix)
    }

    fn scan_block_prefix(&self, block: usize, prefix: &[u8]) -> bool {
        let (start, end) = self.block_bounds(block);
        let head_len = self.data[start] as usize;
        let mut cur = [0u8; MAX_WORD_LEN];
        cur[..head_len].copy_from_slice(&self.data[start + 1..start + 1 + head_len]);
        if &cur[..head_len] >= prefix {
            return cur[..head_len].starts_with(prefix);
        }
        let mut pos = start + 1 + head_len;
        while pos < end {
            let shared = self.data[pos] as usize;
            let suf_len = self.data[pos + 1] as usize;
            let suf = &self.data[pos + 2..pos + 2 + suf_len];
            cur[shared..shared + suf_len].copy_from_slice(suf);
            let cur_len = shared + suf_len;
            pos += 2 + suf_len;
            if &cur[..cur_len] >= prefix {
                return cur[..cur_len].starts_with(prefix);
            }
        }
        false
    }
}

/// Encodes a Thai UTF-8 string (`U+0E01..=U+0E4E`) into compact 1-byte codes on the stack.
pub fn encode_thai(word: &str, out: &mut [u8]) -> Option<usize> {
    let mut len = 0;
    for ch in word.chars() {
        let cp = ch as u32;
        if !(0x0E01..=0x0E4E).contains(&cp) || len >= out.len() {
            return None;
        }
        out[len] = (cp - 0x0E00) as u8;
        len += 1;
    }
    (len > 0).then_some(len)
}

#[inline]
pub fn contains_thai_encoded(encoded: &[u8]) -> bool {
    TH_DICT.contains_bytes(encoded)
}

#[inline]
pub fn has_thai_prefix_encoded(encoded: &[u8]) -> bool {
    TH_DICT.has_prefix_bytes(encoded)
}

pub fn contains_thai(word: &str) -> bool {
    let mut buf = [0u8; MAX_WORD_LEN];
    let Some(len) = encode_thai(word, &mut buf) else {
        return false;
    };
    TH_DICT.contains_bytes(&buf[..len])
}

#[cfg(test)]
pub fn has_thai_prefix(prefix: &str) -> bool {
    let mut buf = [0u8; MAX_WORD_LEN];
    let Some(len) = encode_thai(prefix, &mut buf) else {
        return false;
    };
    TH_DICT.has_prefix_bytes(&buf[..len])
}

pub fn contains_english_lower(word: &str) -> bool {
    EN_DICT.contains_bytes(word.as_bytes())
}

pub fn has_english_prefix_lower(prefix: &str) -> bool {
    EN_DICT.has_prefix_bytes(prefix.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thai_and_english_exact_and_prefix_lookups_work() {
        for word in ["สวัสดี", "ครับ", "ทดสอบ", "แล้ว", "กะเพรา", "ก๋วยเตี๋ยว", "แอป", "พร้อมเพย์", "ใจ", "ทำ"] {
            assert!(contains_thai(word), "missing TH word: {word}");
            assert!(has_thai_prefix(word), "missing TH self-prefix: {word}");
        }
        assert!(has_thai_prefix("สวัส"));
        assert!(has_thai_prefix("ก๋วย"));
        assert!(!contains_thai("สวัส"));
        assert!(!contains_thai("กขคงจฉช"));
        assert!(!has_thai_prefix("กขคงจฉช"));

        for word in ["hello", "world", "windows", "algorithm", "keyboard", "thaiflip", "colour", "kubernetes", "a", "me", "ok"] {
            assert!(contains_english_lower(word), "missing EN word: {word}");
            assert!(has_english_prefix_lower(word), "missing EN self-prefix: {word}");
        }
        assert!(has_english_prefix_lower("algorit"));
        assert!(has_english_prefix_lower("kuberne"));
        assert!(!contains_english_lower("algorit"));
        assert!(!contains_english_lower("xqzvj"));
        assert!(!has_english_prefix_lower("xqzvj"));
    }

    #[test]
    fn first_and_last_entries_in_both_dictionaries_are_reachable() {
        let th_src = include_str!("../assets/dict/th_words.txt");
        let en_src = include_str!("../assets/dict/en_words.txt");
        let th_first = th_src.lines().next().unwrap().trim();
        let th_last = th_src.lines().rev().find(|l| !l.trim().is_empty()).unwrap().trim();
        assert!(contains_thai(th_first), "TH first: {th_first}");
        assert!(contains_thai(th_last), "TH last: {th_last}");

        let en_first = en_src.lines().next().unwrap().trim();
        let en_last = en_src.lines().rev().find(|l| !l.trim().is_empty()).unwrap().trim();
        assert!(contains_english_lower(en_first), "EN first: {en_first}");
        assert!(contains_english_lower(en_last), "EN last: {en_last}");
    }
}

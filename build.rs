use std::{env, fs, path::{Path, PathBuf}, process::Command};

const BLOCK_SIZE: usize = 16;

fn build_front_coded_dict(
    src_path: &Path,
    out_dir: &Path,
    prefix: &str,
    encode: impl Fn(&str) -> Option<Vec<u8>>,
) {
    println!("cargo:rerun-if-changed={}", src_path.display());
    let text = fs::read_to_string(src_path)
        .unwrap_or_else(|e| panic!("Cannot read dictionary {}: {e}", src_path.display()));
    let mut words: Vec<Vec<u8>> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter_map(&encode)
        .filter(|bytes| !bytes.is_empty() && bytes.len() <= 64)
        .collect();
    words.sort();
    words.dedup();

    let mut data = Vec::with_capacity(words.len() * 6);
    let mut index = Vec::with_capacity((words.len() / BLOCK_SIZE + 1) * 4);

    for chunk in words.chunks(BLOCK_SIZE) {
        let offset = u32::try_from(data.len()).expect("dictionary exceeds u32 offset");
        index.extend_from_slice(&offset.to_le_bytes());

        let head = &chunk[0];
        data.push(head.len() as u8);
        data.extend_from_slice(head);

        let mut prev = head.as_slice();
        for word in &chunk[1..] {
            let shared = prev
                .iter()
                .zip(word.iter())
                .take_while(|(a, b)| a == b)
                .count();
            let suffix = &word[shared..];
            data.push(shared as u8);
            data.push(suffix.len() as u8);
            data.extend_from_slice(suffix);
            prev = word.as_slice();
        }
    }

    fs::write(out_dir.join(format!("{prefix}_dict.bin")), &data)
        .expect("Cannot write compiled dictionary data");
    fs::write(out_dir.join(format!("{prefix}_dict.idx")), &index)
        .expect("Cannot write compiled dictionary index");
}

fn encode_thai_word(word: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(word.chars().count());
    for ch in word.chars() {
        let cp = ch as u32;
        if !(0x0E01..=0x0E4E).contains(&cp) {
            return None;
        }
        out.push((cp - 0x0E00) as u8);
    }
    Some(out)
}

fn encode_english_word(word: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(word.len());
    for b in word.bytes() {
        let lower = b.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower == b'\'' {
            out.push(lower);
        } else {
            return None;
        }
    }
    Some(out)
}

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    build_front_coded_dict(Path::new("assets/dict/th_words.txt"), &out, "th", encode_thai_word);
    build_front_coded_dict(Path::new("assets/dict/en_words.txt"), &out, "en", encode_english_word);

    println!("cargo:rerun-if-changed=assets/thaiflip.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");
    if !env::var("TARGET").unwrap().ends_with("windows-msvc") {
        return;
    }
    let kits = PathBuf::from(env::var_os("ProgramFiles(x86)").expect("Windows SDK is required"))
        .join("Windows Kits/10/bin");
    let mut compilers: Vec<_> = fs::read_dir(kits)
        .expect("Install Windows SDK with C++ Build Tools")
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("x64/rc.exe"))
        .filter(|path| path.is_file())
        .collect();
    compilers.sort();
    let compiler = compilers
        .last()
        .expect("Windows SDK resource compiler rc.exe not found");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let major = env::var("CARGO_PKG_VERSION_MAJOR").unwrap();
    let minor = env::var("CARGO_PKG_VERSION_MINOR").unwrap();
    let patch = env::var("CARGO_PKG_VERSION_PATCH").unwrap();
    fs::write(out.join("version.h"), format!(
        "#define APP_VERSION_COMMA {major},{minor},{patch},0\n#define APP_VERSION_STRING \"{version}\"\n"
    )).expect("Cannot write version resource header");
    let resource = out.join("thaiflip.res");
    let result = Command::new(compiler)
        .arg("/nologo")
        .arg("/I")
        .arg(&out)
        .arg(format!("/fo{}", resource.display()))
        .arg("assets/app.rc")
        .status()
        .expect("Cannot start resource compiler");
    assert!(result.success(), "Cannot compile application icon");
    println!("cargo:rustc-link-arg={}", resource.display());
}

// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Model transkrip kolom chat dan utilitas lebar/wrap teks.
//!
//! Semua teks yang disimpan di sini dianggap tidak tepercaya sampai
//! [`crate::terminal::sanitize`] dipanggil saat render; utilitas lebar
//! menghitung karakter lebar ganda dan ANSI (bila ada) sebagai nol.

/// Jenis pesan di kolom chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    User,
    Assistant,
    Tool,
    ToolError,
    Notice,
    Error,
    Info,
    Meta,
}

/// Satu pesan transkrip; `title` opsional (mis. nama tool).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub kind: ChatKind,
    pub title: Option<String>,
    pub body: String,
    pub streaming: bool,
    pub pending: bool,
    pub call_id: Option<String>,
}

impl ChatMessage {
    pub fn new(kind: ChatKind, title: Option<&str>, body: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.map(str::to_string),
            body: body.into(),
            streaming: false,
            pending: false,
            call_id: None,
        }
    }
}

/// Lebar tampilan satu karakter (0 untuk kontrol/combining, 2 untuk lebar Asia).
pub fn char_width(character: char) -> usize {
    let code = character as u32;
    if code == 0 || character.is_control() {
        return 0;
    }
    // Combining marks dan variation selector.
    if matches!(
        code,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
    ) {
        return 0;
    }
    if matches!(
        code,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    ) {
        return 2;
    }
    1
}

/// Lebar tampilan teks (mengabaikan escape CSI agar aman untuk baris berwarna).
pub fn visible_width(text: &str) -> usize {
    let mut width = 0;
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for inner in chars.by_ref() {
                if ('@'..='~').contains(&inner) {
                    break;
                }
            }
            continue;
        }
        width += char_width(character);
    }
    width
}

/// Memotong teks ke lebar tampilan maksimum, memberi elipsis bila terpotong.
pub fn truncate_width(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if visible_width(text) <= width {
        return text.to_string();
    }

    let mut result = String::new();
    let mut used = 0;
    let target = width.saturating_sub(1);
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' && chars.peek() == Some(&'[') {
            result.push(character);
            result.push(chars.next().unwrap_or('['));
            for inner in chars.by_ref() {
                result.push(inner);
                if ('@'..='~').contains(&inner) {
                    break;
                }
            }
            continue;
        }
        let cw = char_width(character);
        if used + cw > target {
            break;
        }
        result.push(character);
        used += cw;
    }
    result.push('…');
    result
}

/// Menyesuaikan teks tepat selebar `width` (potong bila perlu, padding spasi).
pub fn fit_width(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let mut fitted = truncate_width(text, width);
    let used = visible_width(&fitted);
    if used < width {
        fitted.push_str(&" ".repeat(width - used));
    }
    fitted
}

/// Word-wrap teks polos (tanpa ANSI) ke lebar tampilan; newline dipertahankan.
pub fn wrap_plain(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for logical in text.split('\n') {
        let expanded = logical.replace('\t', "    ");
        lines.extend(wrap_line(&expanded, width));
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn wrap_line(line: &str, width: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current: Vec<char> = Vec::new();
    let mut current_width = 0usize;
    let mut last_space: Option<usize> = None;

    for character in line.chars() {
        if character == ' ' {
            if current_width + 1 > width && !current.is_empty() {
                out.push(current.iter().collect());
                current.clear();
                current_width = 0;
                last_space = None;
                continue;
            }
            current.push(' ');
            current_width += 1;
            last_space = Some(current.len() - 1);
            continue;
        }

        let mut char_w = char_width(character).max(1);
        if char_w > width {
            char_w = width;
        }

        if current_width + char_w > width && !current.is_empty() {
            if let Some(space_index) = last_space {
                let tail: Vec<char> = current.split_off(space_index + 1);
                current.pop();
                let finished: String = current.iter().collect();
                out.push(finished.trim_end().to_string());
                current = tail;
                while current.first() == Some(&' ') {
                    current.remove(0);
                }
                current_width = current.iter().map(|value| char_width(*value)).sum();
                last_space = current.iter().rposition(|value| *value == ' ');
            } else {
                out.push(current.iter().collect());
                current.clear();
                current_width = 0;
                last_space = None;
            }
        }

        current.push(character);
        current_width += char_w;
    }

    out.push(current.iter().collect());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lebar_menghitung_ansi_dan_lebar_asia() {
        assert_eq!(visible_width("halo"), 4);
        assert_eq!(visible_width("\u{1b}[31mmerah\u{1b}[0m"), 5);
        assert_eq!(visible_width("世界"), 4);
    }

    #[test]
    fn potong_dan_padding_tepat() {
        assert_eq!(truncate_width("abcdef", 4), "abc…");
        assert_eq!(truncate_width("abc", 5), "abc");
        assert_eq!(fit_width("abc", 5), "abc  ");
        assert_eq!(visible_width(&fit_width("世界!", 6)), 6);
    }

    #[test]
    fn wrap_mempertahankan_newline_dan_kata() {
        let lines = wrap_plain("satu dua tiga\n\nakhir", 9);
        assert_eq!(lines[0], "satu dua");
        assert_eq!(lines[1], "tiga");
        assert_eq!(lines[2], "");
        assert_eq!(lines[3], "akhir");
    }

    #[test]
    fn wrap_kata_panjang_dipotong_paksa() {
        let lines = wrap_plain("abcdefghij", 4);
        assert_eq!(lines, vec!["abcd", "efgh", "ij"]);
        assert!(wrap_plain("", 10).iter().all(|line| line.is_empty()));
    }

    #[test]
    fn pesan_baru_menyimpan_field() {
        let mut message = ChatMessage::new(ChatKind::Tool, Some("read_file"), "");
        message.call_id = Some("c1".into());
        assert_eq!(message.kind, ChatKind::Tool);
        assert_eq!(message.title.as_deref(), Some("read_file"));
        assert!(!message.streaming);
    }
}

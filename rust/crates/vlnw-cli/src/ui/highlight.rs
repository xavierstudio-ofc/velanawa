// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Syntax highlighting terminal ringan (tanpa dependency eksternal) untuk
//! blok kode markdown dan tampilan diff (`+`, `-`, `@@`).

use crate::theme::{Color, Theme};

const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "match", "if", "else", "for",
    "while", "loop", "return", "async", "await", "use", "mod", "const", "static", "where", "true",
    "false", "None", "Some", "Ok", "Err", "def", "class", "import", "from", "function", "export",
    "SELECT", "FROM", "WHERE", "INSERT", "UPDATE", "DELETE", "CREATE", "TABLE", "INDEX",
];

/// Mewarnai blok markdown/diff secara cepat agar nyaman discan di terminal.
pub fn highlight_markdown(theme: &Theme, text: &str) -> String {
    if !theme.enabled() {
        return text.to_string();
    }

    let mut out = Vec::new();
    let mut in_code = false;

    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            out.push(theme.dim(line));
            continue;
        }

        if in_code {
            out.push(highlight_code_line(theme, line));
        } else if line.starts_with("+++ ") || line.starts_with("--- ") || line.starts_with("@@ ") {
            out.push(theme.paint(Color::Primary, line));
        } else if line.starts_with('+') && !line.starts_with("+++") {
            out.push(theme.paint(Color::Success, line));
        } else if line.starts_with('-') && !line.starts_with("---") {
            out.push(theme.paint(Color::Error, line));
        } else if trimmed.starts_with('#') {
            out.push(theme.bold(line));
        } else {
            out.push(line.to_string());
        }
    }

    out.join("\n")
}

fn highlight_code_line(theme: &Theme, line: &str) -> String {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with("--") {
        return theme.dim(line);
    }

    let mut result = String::with_capacity(line.len() + 16);
    let mut token = String::new();

    for ch in line.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            token.push(ch);
        } else {
            flush_token(theme, &mut token, &mut result);
            result.push(ch);
        }
    }
    flush_token(theme, &mut token, &mut result);
    result
}

fn flush_token(theme: &Theme, token: &mut String, out: &mut String) {
    if token.is_empty() {
        return;
    }
    if KEYWORDS.contains(&token.as_str()) {
        out.push_str(&theme.paint(Color::Primary, token));
    } else {
        out.push_str(token);
    }
    token.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_tty_tidak_menyisipkan_ansi() {
        let theme = Theme::new(false);
        let src = "```rust\nfn main() {}\n```";
        assert_eq!(highlight_markdown(&theme, src), src);
    }

    #[test]
    fn tty_mewarnai_diff_dan_keyword() {
        let theme = Theme::new(true);
        let out = highlight_markdown(&theme, "+added line\n-removed line\n```rust\nfn test() {}\n```");
        assert!(out.contains("\u{1b}["));
    }
}

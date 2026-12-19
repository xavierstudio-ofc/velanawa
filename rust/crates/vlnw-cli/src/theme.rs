// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Warna terminal.
//!
//! Paritas dengan `src/cli/ui/theme.ts`: `NO_COLOR` dan `TERM=dumb` selalu
//! menang, lalu `FORCE_COLOR`, dan terakhir deteksi TTY. Bila warna mati,
//! semua fungsi menjadi identitas sehingga output dipipe bebas escape sequence.

use std::env;

/// Warna semantik yang boleh dipakai UI (paritas `ThemeColor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Primary,
    /// Teks dasar; dipakai UI interaktif (F6).
    #[allow(dead_code)]
    Text,
    Muted,
    Success,
    Warning,
    Error,
}

impl Color {
    fn hex(self) -> &'static str {
        match self {
            Self::Primary => "3998E8",
            Self::Text => "EAF2FF",
            Self::Muted => "91A4BD",
            Self::Success => "2ECC71",
            Self::Warning => "F1C40F",
            Self::Error => "EF5350",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    color: bool,
}

impl Theme {
    pub fn new(color: bool) -> Self {
        Self { color }
    }

    /// Menentukan dukungan warna dari environment dan status TTY.
    pub fn detect(is_tty: bool) -> Self {
        Self::new(detect_color_support(is_tty))
    }

    pub fn enabled(&self) -> bool {
        self.color
    }

    /// Truecolor sesuai palet; identitas bila warna mati.
    pub fn paint(&self, color: Color, text: &str) -> String {
        if !self.color {
            return text.to_string();
        }

        let (r, g, b) = hex_to_rgb(color.hex());
        format!("\u{1b}[38;2;{r};{g};{b}m{text}\u{1b}[0m")
    }

    pub fn bold(&self, text: &str) -> String {
        if !self.color {
            return text.to_string();
        }

        format!("\u{1b}[1m{text}\u{1b}[0m")
    }

    pub fn dim(&self, text: &str) -> String {
        self.paint(Color::Muted, text)
    }
}

fn hex_to_rgb(hex: &str) -> (u8, u8, u8) {
    let value = u32::from_str_radix(hex, 16).unwrap_or(0);
    (
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        (value & 0xff) as u8,
    )
}

/// Urutan keputusan warna: `NO_COLOR` → `TERM=dumb` → `FORCE_COLOR` → TTY.
pub fn detect_color_support(is_tty: bool) -> bool {
    if env::var("NO_COLOR").is_ok_and(|value| !value.is_empty()) {
        return false;
    }

    if env::var("TERM").is_ok_and(|value| value == "dumb") {
        return false;
    }

    match env::var("FORCE_COLOR") {
        Ok(value) if value == "0" || value.eq_ignore_ascii_case("false") => return false,
        Ok(value) if !value.is_empty() => return true,
        _ => {}
    }

    is_tty
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identitas_saat_warna_mati() {
        let theme = Theme::new(false);
        assert_eq!(theme.paint(Color::Primary, "halo"), "halo");
        assert_eq!(theme.bold("halo"), "halo");
        assert_eq!(theme.dim("halo"), "halo");
    }

    #[test]
    fn truecolor_saat_warna_hidup() {
        let theme = Theme::new(true);
        assert_eq!(
            theme.paint(Color::Primary, "x"),
            "\u{1b}[38;2;57;152;232mx\u{1b}[0m"
        );
        assert_eq!(
            theme.paint(Color::Success, "x"),
            "\u{1b}[38;2;46;204;113mx\u{1b}[0m"
        );
        assert_eq!(theme.bold("x"), "\u{1b}[1mx\u{1b}[0m");
    }
}

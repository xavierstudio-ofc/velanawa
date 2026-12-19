// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Sanitasi teks tidak tepercaya sebelum ditampilkan.
//!
//! Paritas dengan `src/shared/terminal.ts`. Teks dari model, endpoint, atau
//! file bisa membawa escape sequence (OSC 52 menulis clipboard) dan karakter
//! bidi yang menyamarkan teks. Newline dan tab dipertahankan.

/// Apakah teks mengandung escape/control sequence yang berbahaya.
pub fn has_terminal_control(text: &str) -> bool {
    text.chars().any(|character| {
        matches!(
            character,
            '\u{0}'..='\u{8}'
                | '\u{b}'..='\u{1f}'
                | '\u{7f}'..='\u{9f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{feff}'
        )
    })
}

/// Membersihkan teks; urutan langkah sama dengan versi Node.
pub fn sanitize(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(character) = chars.next() {
        match character {
            '\u{1b}' => match chars.peek() {
                // OSC: ESC ] ... BEL atau ESC \
                Some(']') => {
                    chars.next();
                    while let Some(inner) = chars.next() {
                        if inner == '\u{7}' {
                            break;
                        }
                        if inner == '\u{1b}' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                // CSI: ESC [ parameter final-byte
                Some('[') => {
                    chars.next();
                    while let Some(inner) = chars.next() {
                        // Final byte CSI: 0x40–0x7E.
                        if ('@'..='~').contains(&inner) {
                            break;
                        }
                    }
                }
                // Escape dua karakter lainnya (DCS, SOS, PM, APC, single shift).
                Some('@'..='_') => {
                    chars.next();
                }
                _ => {}
            },
            // Bidi override/isolate dan zero-width yang menyamarkan teks.
            '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => {}
            // C0/C1 kontrol kecuali tab dan newline.
            '\u{0}'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}' => {}
            other => cleaned.push(other),
        }
    }

    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_osc_dibuang() {
        assert_eq!(sanitize("a\u{1b}]0;judul\u{7}b"), "ab");
        assert_eq!(sanitize("a\u{1b}]52;c;xxx\u{1b}\\b"), "ab");
    }

    #[test]
    fn escape_csi_dibuang() {
        assert_eq!(sanitize("\u{1b}[31mmerah\u{1b}[0m"), "merah");
        assert_eq!(sanitize("a\u{1b}[2Jb"), "ab");
    }

    #[test]
    fn newline_dan_tab_dipertahankan() {
        assert_eq!(sanitize("a\n\tb\r"), "a\n\tb");
    }

    #[test]
    fn bidi_dan_zero_width_dibuang() {
        assert_eq!(sanitize("a\u{202e}b\u{200b}c\u{feff}d"), "abcd");
    }

    #[test]
    fn deteksi_kontrol() {
        assert!(has_terminal_control("a\u{1b}[31m"));
        assert!(has_terminal_control("a\u{202e}b"));
        assert!(!has_terminal_control("a\n\tb"));
    }

    #[test]
    fn teks_biasa_tidak_berubah() {
        assert_eq!(sanitize("C:\\Users\\prnjs"), "C:\\Users\\prnjs");
    }
}

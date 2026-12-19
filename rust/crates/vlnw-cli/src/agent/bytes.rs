// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Pemotongan teks berbasis byte UTF-8.
//!
//! Paritas dengan `src/shared/bytes.ts`: batas output tool dan pembacaan file
//! memakai aturan yang sama supaya tidak memecah karakter multibyte.

pub struct TruncatedText {
    pub text: String,
    pub truncated: bool,
}

pub struct TruncatedBytes<'a> {
    pub bytes: &'a [u8],
    pub truncated: bool,
}

/// Memotong buffer tanpa memecah karakter multibyte.
///
/// Algoritmanya harus sama dengan `truncateUtf8Bytes` versi Node karena
/// `read_file` memotong buffer dulu baru men-decode.
pub fn truncate_utf8_bytes(bytes: &[u8], max_bytes: usize) -> TruncatedBytes<'_> {
    if bytes.len() <= max_bytes {
        return TruncatedBytes {
            bytes,
            truncated: false,
        };
    }

    if max_bytes == 0 {
        return TruncatedBytes {
            bytes: &[],
            truncated: true,
        };
    }

    let mut lead = max_bytes - 1;
    while lead > 0 && (0x80..0xC0).contains(&bytes[lead]) {
        lead -= 1;
    }

    let first = bytes[lead];
    let length = if first < 0x80 {
        1
    } else if first >= 0xF0 {
        4
    } else if first >= 0xE0 {
        3
    } else {
        2
    };

    let end = if lead + length <= max_bytes {
        max_bytes
    } else {
        lead
    };

    TruncatedBytes {
        bytes: &bytes[..end],
        truncated: true,
    }
}

/// Memotong tanpa memecah karakter multibyte di batas `max_bytes`.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> TruncatedText {
    let limited = truncate_utf8_bytes(text.as_bytes(), max_bytes);
    TruncatedText {
        text: String::from_utf8_lossy(limited.bytes).to_string(),
        truncated: limited.truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teks_pendek_tidak_dipotong() {
        let result = truncate_utf8("halo", 10);
        assert_eq!(result.text, "halo");
        assert!(!result.truncated);
    }

    #[test]
    fn batas_nol_menghasilkan_kosong() {
        let result = truncate_utf8("halo", 0);
        assert_eq!(result.text, "");
        assert!(result.truncated);
    }

    #[test]
    fn multibyte_tidak_pecah() {
        // "é" = 2 byte; batas 1 byte harus menghasilkan string kosong.
        let result = truncate_utf8("é", 1);
        assert_eq!(result.text, "");
        assert!(result.truncated);

        let result = truncate_utf8("aé", 2);
        assert_eq!(result.text, "a");
        assert!(result.truncated);
    }

    #[test]
    fn potong_buffer_sama_dengan_node() {
        // Sama dengan truncateUtf8Bytes: 2 byte pertama "aé" → "a".
        assert_eq!(truncate_utf8_bytes(b"a\xC3\xA9", 2).bytes, b"a");
        assert!(!truncate_utf8_bytes(b"halo", 10).truncated);
        assert_eq!(truncate_utf8_bytes(b"halo", 0).bytes, b"");
        // Batas jatuh di tengah emoji 4 byte → pemimpin tidak disertakan.
        assert_eq!(truncate_utf8_bytes(b"x\xF0\x9F\x98\x80", 4).bytes, b"x");
    }

    #[test]
    fn emoji_utuh_atau_tidak_dipotong_sama_sekali() {
        // "😀" = 4 byte.
        assert_eq!(truncate_utf8("😀", 4).text, "😀");
        assert_eq!(truncate_utf8("😀", 3).text, "");
        assert_eq!(truncate_utf8("x😀", 5).text, "x😀");
        assert_eq!(truncate_utf8("x😀", 4).text, "x");
    }
}

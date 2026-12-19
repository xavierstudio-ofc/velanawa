// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Banner ASCII untuk `--version` dan startup.
//!
//! Karakter block dipakai bila terminal cukup lebar; terminal sempit memakai
//! wordmark agar tidak terpotong. Literal di sini wajib sama dengan
//! `src/cli/ui/banner.ts`.

pub const WORDMARK: &str = "VELANAWA";

pub const BANNER_ART: [&str; 6] = [
    "██╗   ██╗███████╗██╗      █████╗ ███╗   ██╗ █████╗ ██╗    ██╗ █████╗ ",
    "██║   ██║██╔════╝██║     ██╔══██╗████╗  ██║██╔══██╗██║    ██║██╔══██╗",
    "██║   ██║█████╗  ██║     ███████║██╔██╗ ██║███████║██║ █╗ ██║███████║",
    "╚██╗ ██╔╝██╔══╝  ██║     ██╔══██║██║╚██╗██║██╔══██║██║███╗██║██╔══██║",
    " ╚████╔╝ ███████╗███████╗██║  ██║██║ ╚████║██║  ██║╚███╔███╔╝██║  ██║",
    "  ╚═══╝  ╚══════╝╚══════╝╚═╝  ╚═╝╚═╝  ╚═══╝╚═╝  ╚═╝ ╚══╝╚══╝ ╚═╝  ╚═╝",
];

/// Lebar banner dalam karakter (bukan byte).
pub fn banner_width() -> usize {
    BANNER_ART
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0)
}

/// Baris banner sesuai lebar terminal; tanpa ANSI (pewarnaan oleh pemanggil).
pub fn render_banner(columns: usize) -> Vec<&'static str> {
    if columns >= banner_width() {
        BANNER_ART.to_vec()
    } else {
        vec![WORDMARK]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semua_baris_sama_lebar() {
        let width = banner_width();
        for line in BANNER_ART {
            assert_eq!(line.chars().count(), width);
        }
    }

    #[test]
    fn terminal_sempit_memakai_wordmark() {
        assert_eq!(render_banner(10), vec![WORDMARK]);
        assert_eq!(render_banner(banner_width() - 1), vec![WORDMARK]);
    }

    #[test]
    fn terminal_lebar_memakai_art() {
        assert_eq!(render_banner(banner_width()), BANNER_ART.to_vec());
    }
}

// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Menu perintah yang muncul saat baris input diawali `/`.
//!
//! Paritas dengan `src/cli/ui/slash-menu.ts`: hanya argumen pertama yang
//! menyaring, maksimum 8 baris, dan tidak ada escape sequence saat bukan TTY.

const MAX_ROWS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub name: String,
    pub description: String,
}

/// Menyaring perintah berdasarkan potongan yang diketik setelah `/`.
pub fn filter_commands(commands: &[(&str, &str)], line: &str) -> Vec<MenuEntry> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('/') {
        return Vec::new();
    }

    let query = &trimmed[1..];
    if query.contains(' ') {
        return Vec::new();
    }

    let needle = query.to_lowercase();
    commands
        .iter()
        .filter(|(name, _)| name[1..].to_lowercase().starts_with(&needle))
        .map(|(name, description)| MenuEntry {
            name: (*name).to_string(),
            description: (*description).to_string(),
        })
        .collect()
}

/// Merender blok menu (tanpa escape bila warna mati).
pub fn render_menu(entries: &[MenuEntry], columns: usize, color: bool) -> String {
    let visible = &entries[..entries.len().min(MAX_ROWS)];
    let width = visible
        .iter()
        .map(|entry| entry.name.chars().count() + 4)
        .max()
        .unwrap_or(0);

    let mut lines: Vec<String> = visible
        .iter()
        .map(|entry| {
            let name = format!("{:<width$}", entry.name, width = width);
            let room = columns.saturating_sub(width + 2).max(8);
            let description = if entry.description.chars().count() > room {
                let mut cut: String = entry.description.chars().take(room - 1).collect();
                cut.push('…');
                cut
            } else {
                entry.description.clone()
            };
            if color {
                format!("  \u{1b}[38;5;245m{name}\u{1b}[0m\u{1b}[2m{description}\u{1b}[0m")
            } else {
                format!("  {name}{description}")
            }
        })
        .collect();

    if entries.len() > visible.len() {
        let rest = entries.len() - visible.len();
        lines.push(if color {
            format!("  \u{1b}[2m… {rest} perintah lain\u{1b}[0m")
        } else {
            format!("  … {rest} perintah lain")
        });
    }

    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMANDS: [(&str, &str); 3] = [
        ("/help", "bantuan"),
        ("/exit", "keluar"),
        ("/effort", "tingkat usaha"),
    ];

    #[test]
    fn menyaring_tanpa_slash_tidak_menampilkan() {
        assert!(filter_commands(&COMMANDS, "help").is_empty());
        assert!(filter_commands(&COMMANDS, "/help sekarang").is_empty());
    }

    #[test]
    fn awalan_dicocokkan() {
        let entries = filter_commands(&COMMANDS, "/e");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "/exit");
    }

    #[test]
    fn menu_dibatasi_dan_memakai_elipsis() {
        let entries: Vec<MenuEntry> = (0..12)
            .map(|index| MenuEntry {
                name: format!("/cmd{index}"),
                description: "x".repeat(200),
            })
            .collect();
        let text = render_menu(&entries, 40, false);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), MAX_ROWS + 1);
        assert!(lines[0].ends_with('…') || lines[0].contains('…'));
        assert!(text.contains("4 perintah lain"));
    }
}

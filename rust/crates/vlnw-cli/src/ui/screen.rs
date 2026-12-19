// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Layar penuh gaya terminal untuk sesi interaktif.
//!
//! Paritas dengan `src/cli/ui/screen.ts`: alternate screen hanya dipakai bila
//! stdin dan stdout benar-benar TTY, sehingga output yang dipipe tidak pernah
//! menerima escape sequence. Cleanup idempoten lewat `Drop`.

const ENTER: &str = "\u{1b}[?1049h";
const LEAVE: &str = "\u{1b}[?1049l";
const HIDE: &str = "\u{1b}[?25l";
const SHOW: &str = "\u{1b}[?25h";
const HOME_CLEAR: &str = "\u{1b}[H\u{1b}[J";

/// Membungkus sesi dengan alternate screen; no-op bila bukan TTY.
pub struct Screen {
    interactive: bool,
    closed: bool,
}

impl Screen {
    pub fn open(interactive: bool) -> Self {
        if interactive {
            print!("{ENTER}");
            flush();
        }

        Self {
            interactive,
            closed: false,
        }
    }

    pub fn interactive(&self) -> bool {
        self.interactive
    }

    /// Mengembalikan terminal ke layar asli; aman dipanggil berkali-kali.
    pub fn close(&mut self) {
        if self.closed || !self.interactive {
            return;
        }

        self.closed = true;
        print!("{SHOW}{LEAVE}");
        flush();
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.close();
    }
}

fn flush() {
    use std::io::Write;
    let _ = std::io::stdout().flush();
}

/// Menggambar ulang seluruh layar dari daftar baris.
pub fn paint_screen(lines: &[String]) {
    println!("{HIDE}{HOME_CLEAR}{}{SHOW}", lines.join("\r\n"));
    flush();
}

/// Memotong baris agar tidak melewati lebar terminal.
///
/// Escape sequence (CSI ... m) dihitung nol supaya baris berwarna tidak
/// terpotong di tengah kode warna; baris yang dipotong diberi elipsis.
pub fn fit_line(line: &str, columns: usize) -> String {
    if columns == 0 {
        return String::new();
    }

    let characters: Vec<char> = line.chars().collect();
    let mut visible = 0;
    let mut index = 0;

    while index < characters.len() {
        if characters[index] == '\u{1b}' && characters.get(index + 1) == Some(&'[') {
            // Maju sampai final byte CSI (0x40–0x7E).
            index += 2;
            while index < characters.len() {
                let current = characters[index];
                index += 1;
                if ('@'..='~').contains(&current) {
                    break;
                }
            }
            continue;
        }

        if visible >= columns {
            let prefix: String = characters[..index].iter().collect();
            return format!("{}\u{1b}[0m…", prefix.trim_end());
        }

        visible += 1;
        index += 1;
    }

    line.to_string()
}

/// Baris status ringkas: mode, effort, model, lalu nama folder workspace.
pub fn status_line(mode: &str, effort: &str, model: Option<&str>, workspace: &str) -> String {
    let folder = workspace
        .split(['\\', '/'])
        .filter(|part| !part.is_empty())
        .last()
        .unwrap_or(workspace);
    format!(
        "{mode} · effort {effort} · {} · {folder}",
        model.unwrap_or("belum ada model")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memotong_tanpa_merusak_warna() {
        let line = "\u{1b}[31mabcdefghij\u{1b}[0m";
        let fitted = fit_line(line, 5);
        assert!(fitted.ends_with('…'));
        assert!(fitted.starts_with("\u{1b}[31mabcde"));
    }

    #[test]
    fn baris_pendek_tidak_berubah() {
        assert_eq!(fit_line("halo", 80), "halo");
    }

    #[test]
    fn status_memakai_nama_folder() {
        assert_eq!(
            status_line("build", "medium", Some("mock/model-x"), "C:\\proyek\\demo"),
            "build · effort medium · mock/model-x · demo"
        );
    }

    #[test]
    fn status_tanpa_model() {
        assert!(status_line("plan", "low", None, "/home/x").contains("belum ada model"));
    }
}

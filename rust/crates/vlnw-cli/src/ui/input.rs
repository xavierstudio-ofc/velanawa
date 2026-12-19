// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Pembaca baris interaktif.
//!
//! Mode TTY memakai `crossterm` (raw mode, menu `/`, Ctrl+C/Ctrl+D); mode pipa
//! membaca stdin per baris tanpa escape sequence agar output tetap bersih.
//! Satu pembaca dipakai bersama prompt utama dan approval sehingga baris
//! jawaban approval tidak pernah diproses ulang sebagai perintah.

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

use crate::ui::slash_menu::{filter_commands, render_menu};
use crate::ui::tui::TuiHandle;

/// Apakah stdin terhubung ke terminal.
pub fn stdin_is_tty() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputEvent {
    Line(String),
    /// Ctrl+C saat menunggu input.
    Interrupt,
    Eof,
}

pub struct Input {
    tty: bool,
    columns: usize,
    color: bool,
    buffer: String,
    menu_height: usize,
    raw: bool,
    commands: Vec<(&'static str, &'static str)>,
    tui: Option<TuiHandle>,
}

impl Input {
    pub fn new(
        tty: bool,
        columns: usize,
        color: bool,
        commands: Vec<(&'static str, &'static str)>,
    ) -> Self {
        let raw = tty && enable_raw_mode().is_ok();
        Self {
            tty,
            columns,
            color,
            buffer: String::new(),
            menu_height: 0,
            raw,
            commands,
            tui: None,
        }
    }

    /// Memakai kotak input TUI layar penuh (bukan cetak inline).
    pub fn with_tui(mut self, tui: TuiHandle) -> Self {
        self.tui = Some(tui);
        self
    }

    /// Membaca satu baris; `header` hanya dipakai pada TTY non-TUI.
    pub fn read_line(&mut self, header: &str) -> InputEvent {
        if !self.tty {
            return self.read_piped();
        }
        if let Some(tui) = self.tui.clone() {
            return self.read_tui(&tui, header);
        }

        self.buffer.clear();
        self.menu_height = 0;
        if !header.is_empty() {
            print(&format!("{header}\n"));
        }
        print("velanawa\u{1b}[2m › \u{1b}[0m");

        loop {
            match event::read() {
                Ok(Event::Key(key)) => {
                    if let Some(event) = self.handle_key(key) {
                        return event;
                    }
                }
                // Resize dan event lain tidak mengubah baris.
                Ok(_) => {}
                Err(_) => return InputEvent::Eof,
            }
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> Option<InputEvent> {
        // Windows mengirim event Release untuk setiap tombol; tanpa filter ini
        // satu ketikan diproses dua kali ("exxiitt") dan Enter me-submit dua
        // kali. Repeat (tahan tombol) tetap dihitung sebagai Press.
        if key.kind == KeyEventKind::Release {
            return None;
        }

        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if control => {
                self.erase_menu();
                print("\r\n");
                return Some(InputEvent::Interrupt);
            }
            KeyCode::Char('d') if control && self.buffer.is_empty() => {
                self.erase_menu();
                print("\r\n");
                return Some(InputEvent::Eof);
            }
            KeyCode::Enter => {
                self.erase_menu();
                print("\r\n");
                let line = std::mem::take(&mut self.buffer);
                return Some(InputEvent::Line(line));
            }
            KeyCode::Backspace => {
                if self.buffer.pop().is_some() {
                    print("\u{8} \u{8}");
                    self.update_menu();
                }
                return None;
            }
            KeyCode::Char(character) => {
                if control {
                    return None;
                }
                self.buffer.push(character);
                print(&character.to_string());
            }
            _ => return None,
        }

        self.update_menu();
        None
    }

    fn read_tui(&mut self, tui: &TuiHandle, header: &str) -> InputEvent {
        let prompt = if header.trim().is_empty() {
            "jawab › "
        } else {
            "velanawa › "
        };
        self.buffer.clear();
        tui.begin_input(
            prompt,
            &self.buffer,
            filter_commands(&self.commands, &self.buffer),
        );

        loop {
            match event::read() {
                Ok(Event::Key(key)) => {
                    // Event Release Windows diabaikan supaya satu ketikan tidak
                    // diproses dua kali; Repeat tetap dihitung.
                    if key.kind == KeyEventKind::Release {
                        continue;
                    }
                    let control = key.modifiers.contains(KeyModifiers::CONTROL);
                    match key.code {
                        KeyCode::Char('c') if control => {
                            tui.end_input();
                            return InputEvent::Interrupt;
                        }
                        KeyCode::Char('d') if control && self.buffer.is_empty() => {
                            tui.end_input();
                            return InputEvent::Eof;
                        }
                        KeyCode::Char('u') if control => {
                            self.buffer.clear();
                            tui.update_input(
                                prompt,
                                &self.buffer,
                                filter_commands(&self.commands, &self.buffer),
                            );
                        }
                        KeyCode::Char(character) if !control => {
                            self.buffer.push(character);
                            tui.update_input(
                                prompt,
                                &self.buffer,
                                filter_commands(&self.commands, &self.buffer),
                            );
                        }
                        KeyCode::Backspace => {
                            if self.buffer.pop().is_some() {
                                tui.update_input(
                                    prompt,
                                    &self.buffer,
                                    filter_commands(&self.commands, &self.buffer),
                                );
                            }
                        }
                        KeyCode::Enter => {
                            let line = std::mem::take(&mut self.buffer);
                            tui.end_input();
                            return InputEvent::Line(line);
                        }
                        KeyCode::PageUp => tui.scroll_page(1),
                        KeyCode::PageDown => tui.scroll_page(-1),
                        KeyCode::Home => tui.scroll_to_top(),
                        KeyCode::End => tui.scroll_to_bottom(),
                        KeyCode::Up => tui.scroll_by(1),
                        KeyCode::Down => tui.scroll_by(-1),
                        _ => {}
                    }
                }
                Ok(Event::Resize(columns, rows)) => tui.resize(columns, rows),
                Ok(_) => {}
                Err(_) => {
                    tui.end_input();
                    return InputEvent::Eof;
                }
            }
        }
    }

    fn read_piped(&mut self) -> InputEvent {
        use std::io::BufRead;

        self.buffer.clear();
        let stdin = std::io::stdin();
        let mut lock = stdin.lock();
        let mut line = String::new();
        match lock.read_line(&mut line) {
            Ok(0) => InputEvent::Eof,
            Ok(_) => InputEvent::Line(line.trim_end_matches(['\r', '\n']).to_string()),
            Err(_) => InputEvent::Eof,
        }
    }

    /// Menu hanya digambar saat hasilnya berubah; blok lama dihapus lebih dulu.
    fn update_menu(&mut self) {
        let entries = filter_commands(&self.commands, &self.buffer);
        self.erase_menu();
        if entries.is_empty() {
            return;
        }

        let block = render_menu(&entries, self.columns, self.color);
        let height = block.lines().count();
        print(&format!("\n{block}\u{1b}[{height}A"));
        self.menu_height = height;
    }

    fn erase_menu(&mut self) {
        if self.menu_height == 0 {
            return;
        }

        let height = self.menu_height;
        print(&format!("\u{1b}[{height}B\u{1b}[J\u{1b}[{height}A"));
        self.menu_height = 0;
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        if self.raw {
            let _ = disable_raw_mode();
        }
    }
}

fn print(text: &str) {
    use std::io::Write;
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let _ = write!(lock, "{text}");
    let _ = lock.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, kind: KeyEventKind) -> KeyEvent {
        KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind)
    }

    #[test]
    fn event_release_diabaikan() {
        let mut input = Input::new(false, 80, false, Vec::new());
        assert!(input
            .handle_key(key(KeyCode::Char('h'), KeyEventKind::Press))
            .is_none());
        assert!(input
            .handle_key(key(KeyCode::Char('h'), KeyEventKind::Release))
            .is_none());
        assert!(input
            .handle_key(key(KeyCode::Char('a'), KeyEventKind::Press))
            .is_none());
        assert!(input
            .handle_key(key(KeyCode::Char('a'), KeyEventKind::Release))
            .is_none());
        assert_eq!(input.buffer, "ha");
    }

    #[test]
    fn release_enter_tidak_submit_dua_kali() {
        let mut input = Input::new(false, 80, false, Vec::new());
        input.buffer = "x".to_string();
        assert!(input
            .handle_key(key(KeyCode::Enter, KeyEventKind::Release))
            .is_none());
        assert_eq!(input.buffer, "x");
        assert_eq!(
            input.handle_key(key(KeyCode::Enter, KeyEventKind::Press)),
            Some(InputEvent::Line("x".to_string()))
        );
    }
}

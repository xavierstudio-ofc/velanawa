// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Komponen UI interaktif.
//!
//! Paritas dengan `src/cli/ui/*`: semua teks operasional memakai
//! [`crate::terminal::sanitize`], dan tidak ada escape sequence yang ditulis
//! saat stdin/stdout bukan TTY.

pub mod activity;
pub mod approval;
pub mod attachment;
pub mod chat;
pub mod highlight;
pub mod input;
pub mod screen;
pub mod sidebar;
pub mod slash_menu;
pub mod tui;
pub mod usage;

// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Implementasi tool nyata.
//!
//! Paritas dengan `src/tools/*`. Semua path dari model adalah data tidak
//! tepercaya dan wajib lewat [`workspace::Workspace`]; tidak ada tool yang
//! menyentuh filesystem secara langsung.

pub mod backup;
pub mod diff;
pub mod browser;
pub mod editor;
pub mod filesystem;
pub mod git;
pub mod input;
pub mod planner;
pub mod process;
pub mod register;
pub mod shell;
pub mod workspace;

/// Kesalahan tool: `message` dibaca model, `code` untuk penegasan internal.
///
/// Versi Node mengirim hanya `message`; kode dipertahankan agar test bisa
/// memastikan kelas kesalahannya tanpa bergantung pada teks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
}

impl ToolError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for ToolError {}

impl From<workspace::PathSafetyError> for ToolError {
    fn from(error: workspace::PathSafetyError) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}

impl From<backup::BackupError> for ToolError {
    fn from(error: backup::BackupError) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}

impl From<input::ToolInputError> for ToolError {
    fn from(error: input::ToolInputError) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}

pub type ToolRun = Result<String, ToolError>;

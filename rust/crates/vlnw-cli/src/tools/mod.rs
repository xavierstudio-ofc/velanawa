// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Implementasi tool nyata.
//!
//! Paritas dengan `src/tools/*`. Semua path dari model adalah data tidak
//! tepercaya dan wajib lewat [`workspace::Workspace`]; tidak ada tool yang
//! menyentuh filesystem secara langsung.

pub mod backup;
pub mod browser;
pub mod diff;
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

/// Pemisah internal untuk kode error terstruktur pada output tool.
///
/// Karakter kontrol ini tidak pernah sampai ke pengguna maupun model: ia
/// dipisahkan coordinator lalu dibuang sebelum output dikirim/ditampilkan.
pub const TOOL_ERROR_SEPARATOR: char = '\u{1f}';

/// Membentuk output error tool yang membawa kode stabilnya.
pub fn coded_tool_error(code: &'static str, message: impl Into<String>) -> String {
    format!(
        "{TOOL_ERROR_SEPARATOR}{code}{TOOL_ERROR_SEPARATOR}{}",
        message.into()
    )
}

/// Memisahkan `(kode, pesan)` dari output error terstruktur.
pub fn split_coded_tool_error(output: &str) -> Option<(&str, &str)> {
    let rest = output.strip_prefix(TOOL_ERROR_SEPARATOR)?;
    let (code, message) = rest.split_once(TOOL_ERROR_SEPARATOR)?;
    if code.starts_with("ERR_") && !code.contains(char::is_whitespace) {
        Some((code, message))
    } else {
        None
    }
}

/// Error internal yang membawa kode stabil untuk dikirim ke coordinator.
pub trait CodedToolFailure {
    fn failure_code(&self) -> &'static str;
    fn failure_message(&self) -> &str;
}

impl CodedToolFailure for workspace::PathSafetyError {
    fn failure_code(&self) -> &'static str {
        self.code
    }

    fn failure_message(&self) -> &str {
        &self.message
    }
}

impl CodedToolFailure for input::ToolInputError {
    fn failure_code(&self) -> &'static str {
        self.code
    }

    fn failure_message(&self) -> &str {
        &self.message
    }
}

impl CodedToolFailure for ToolError {
    fn failure_code(&self) -> &'static str {
        self.code
    }

    fn failure_message(&self) -> &str {
        &self.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kode_error_terstruktur_dipisahkan() {
        let coded = coded_tool_error("ERR_PATH_NOT_FOUND", "Path tidak ditemukan.");
        assert_eq!(
            split_coded_tool_error(&coded),
            Some(("ERR_PATH_NOT_FOUND", "Path tidak ditemukan."))
        );
        assert!(split_coded_tool_error("pesan biasa").is_none());
        assert!(split_coded_tool_error(&format!(
            "{TOOL_ERROR_SEPARATOR}BUKAN_KODE{TOOL_ERROR_SEPARATOR}pesan"
        ))
        .is_none());
    }
}

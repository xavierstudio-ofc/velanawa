// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Registry tool untuk satu run.
//!
//! Paritas dengan `src/agent/tools.ts`. Registry tidak mengeksekusi apa pun;
//! eksekusi wajib lewat [`crate::agent::coordinator::ToolCoordinator`]. Nama
//! tidak valid dan duplikat ditolak agar model tidak bisa menimpa tool lain.

use std::future::Future;
use std::pin::Pin;

use serde_json::Value;

use crate::agent::types::ToolPermission;
use crate::errors::VelanawaError;

pub type ToolFuture = Pin<Box<dyn Future<Output = Result<ToolOutcome, String>> + Send + 'static>>;

/// Hasil satu eksekusi tool sebelum dibatasi coordinator.
#[derive(Debug, Clone)]
pub struct ToolOutcome {
    pub output: String,
    /// `true` bila tool melaporkan kegagalan yang terlihat oleh model.
    pub is_error: bool,
}

/// Konteks yang diberikan ke implementasi tool.
#[derive(Clone)]
pub struct ToolContext {
    pub workspace: std::path::PathBuf,
    pub tool_output_bytes: usize,
    /// Bila ada, output live dari tool shell ikut ditampilkan ke pengguna.
    pub output_sink: Option<crate::tools::process::OutputSink>,
}

pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub permission: ToolPermission,
    pub timeout_ms: Option<u64>,
    execute: std::sync::Arc<dyn Fn(Value, ToolContext) -> ToolFuture + Send + Sync>,
}

/// Klon berbagi implementasi yang sama; dipakai subagent untuk memakai tool
/// parent apa adanya (bukan salinan yang tidak mengeksekusi apa pun).
impl Clone for ToolDefinition {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            description: self.description.clone(),
            input_schema: self.input_schema.clone(),
            permission: self.permission,
            timeout_ms: self.timeout_ms,
            execute: self.execute.clone(),
        }
    }
}

impl ToolDefinition {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
        permission: ToolPermission,
        execute: impl Fn(Value, ToolContext) -> ToolFuture + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
            permission,
            timeout_ms: None,
            execute: std::sync::Arc::new(execute),
        }
    }

    pub fn with_timeout(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = Some(timeout_ms);
        self
    }

    pub fn call(&self, input: Value, context: ToolContext) -> ToolFuture {
        (self.execute)(input, context)
    }
}

impl std::fmt::Debug for ToolDefinition {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ToolDefinition")
            .field("name", &self.name)
            .field("permission", &self.permission)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub struct ToolRegistry {
    tools: Vec<ToolDefinition>,
}

/// Skema yang dikirim ke provider.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSchema {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Nama tool: huruf kecil, angka, garis bawah; maksimum 64 karakter.
fn valid_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }

    name.len() <= 64
        && characters.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        })
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, tool: ToolDefinition) -> Result<(), VelanawaError> {
        if !valid_name(&tool.name) {
            return Err(VelanawaError::new(
                "ERR_TOOL_NAME_INVALID",
                format!("Nama tool tidak valid: {}", tool.name),
            ));
        }

        if tool.description.trim().is_empty() {
            return Err(VelanawaError::new(
                "ERR_TOOL_DESCRIPTION_EMPTY",
                format!("Tool {} harus punya deskripsi.", tool.name),
            ));
        }

        if !tool.input_schema.is_object() {
            return Err(VelanawaError::new(
                "ERR_TOOL_SCHEMA_INVALID",
                format!("inputSchema tool {} harus objek JSON Schema.", tool.name),
            ));
        }

        if self.find(&tool.name).is_some() {
            return Err(VelanawaError::new(
                "ERR_TOOL_DUPLICATE",
                format!("Tool {} sudah terdaftar.", tool.name),
            ));
        }

        self.tools.push(tool);
        Ok(())
    }

    pub fn unregister(&mut self, name: &str) -> bool {
        let before = self.tools.len();
        self.tools.retain(|tool| tool.name != name);
        self.tools.len() != before
    }

    pub fn find(&self, name: &str) -> Option<&ToolDefinition> {
        self.tools.iter().find(|tool| tool.name == name)
    }

    /// Salinan registry yang berbagi implementasi tool; dipakai subagent agar
    /// memakai tool nyata tanpa bisa menumbuhkan registry parent.
    pub fn duplicate(&self) -> Self {
        Self {
            tools: self.tools.clone(),
        }
    }

    pub fn list(&self) -> &[ToolDefinition] {
        &self.tools
    }

    /// Urutan stabil sesuai pendaftaran.
    pub fn schemas(&self) -> Vec<ToolSchema> {
        self.tools
            .iter()
            .map(|tool| ToolSchema {
                name: tool.name.clone(),
                description: tool.description.clone(),
                input_schema: tool.input_schema.clone(),
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    pub fn len(&self) -> usize {
        self.tools.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(name: &str) -> ToolDefinition {
        ToolDefinition::new(
            name,
            "deskripsi",
            json!({ "type": "object" }),
            ToolPermission::Read,
            |_input, _context| {
                Box::pin(async {
                    Ok(ToolOutcome {
                        output: String::new(),
                        is_error: false,
                    })
                })
            },
        )
    }

    #[test]
    fn nama_tidak_valid_ditolak() {
        let mut registry = ToolRegistry::new();
        assert_eq!(
            registry.register(tool("Huruf")).unwrap_err().code,
            "ERR_TOOL_NAME_INVALID"
        );
        assert_eq!(
            registry.register(tool("1angka")).unwrap_err().code,
            "ERR_TOOL_NAME_INVALID"
        );
        assert!(registry.register(tool("baca_file")).is_ok());
    }

    #[test]
    fn duplikat_dan_deskripsi_kosong_ditolak() {
        let mut registry = ToolRegistry::new();
        registry.register(tool("a")).unwrap();

        assert_eq!(
            registry.register(tool("a")).unwrap_err().code,
            "ERR_TOOL_DUPLICATE"
        );

        let mut empty = tool("b");
        empty.description = "   ".into();
        assert_eq!(
            registry.register(empty).unwrap_err().code,
            "ERR_TOOL_DESCRIPTION_EMPTY"
        );
    }

    #[test]
    fn unregister_mengembalikan_status() {
        let mut registry = ToolRegistry::new();
        registry.register(tool("a")).unwrap();
        assert!(registry.unregister("a"));
        assert!(!registry.unregister("a"));
        assert!(registry.is_empty());
    }

    #[test]
    fn schema_mempertahankan_urutan() {
        let mut registry = ToolRegistry::new();
        registry.register(tool("b")).unwrap();
        registry.register(tool("a")).unwrap();
        let names: Vec<String> = registry.schemas().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["b", "a"]);
    }
}

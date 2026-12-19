// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Pendaftaran seluruh tool nyata ke satu registry.
//!
//! Satu tempat saja supaya daftar tool tidak pernah berbeda antara TUI,
//! subagent, dan test. `subagent_run` hanya didaftarkan bila host disediakan
//! (butuh provider); tanpa host tool itu tidak ada sehingga model tidak bisa
//! memanggilnya.

use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::agent::subagent::{create_subagent_tool, SubagentHost, TaskBoard};
use crate::agent::tools::ToolRegistry;
use crate::tools::browser::{create_browser_tools, BrowserLimits};
use crate::tools::editor::create_editor_tools;
use crate::tools::filesystem::{create_filesystem_tools, FilesystemLimits};
use crate::tools::git::{create_git_tools, git_environment, GitLimits};
use crate::tools::planner::{create_planner_tools, Planner, PlannerLimits};
use crate::tools::shell::{create_shell_tools, shell_environment, ShellLimits};
use crate::tools::ToolError;

pub struct RegisterOptions {
    pub workspace: std::path::PathBuf,
    pub filesystem: FilesystemLimits,
    pub shell: ShellLimits,
    pub git: GitLimits,
    pub browser: BrowserLimits,
    pub planner: PlannerLimits,
    /// `false` hanya untuk test yang tidak ingin menulis backup.
    pub backups: bool,
    pub editor_timeout_ms: u64,
    /// Bila ada, `subagent_run` ikut didaftarkan.
    pub subagent: Option<Arc<SubagentHost>>,
    pub task_board: Option<Arc<Mutex<TaskBoard>>>,
}

impl RegisterOptions {
    pub fn new(workspace: &Path) -> Self {
        Self {
            workspace: workspace.to_path_buf(),
            filesystem: FilesystemLimits::default(),
            shell: ShellLimits::default(),
            git: GitLimits::default(),
            browser: BrowserLimits::default(),
            planner: PlannerLimits::default(),
            backups: true,
            editor_timeout_ms: 15_000,
            subagent: None,
            task_board: None,
        }
    }
}

/// Mendaftarkan semua tool; duplikat nama tetap ditolak registry.
pub fn register_all_tools(
    registry: &mut ToolRegistry,
    options: RegisterOptions,
) -> Result<(), ToolError> {
    let mut tools = Vec::new();

    tools.extend(create_filesystem_tools(
        &options.workspace,
        options.filesystem,
        options.backups,
    )?);
    tools.extend(create_shell_tools(
        &options.workspace,
        options.shell,
        shell_environment(),
    )?);
    tools.extend(create_git_tools(
        &options.workspace,
        options.git,
        git_environment(),
    )?);
    tools.extend(create_browser_tools(options.browser));
    tools.extend(create_editor_tools(
        &options.workspace,
        options.editor_timeout_ms,
    )?);
    tools.extend(create_planner_tools(Arc::new(Mutex::new(Planner::new(
        options.planner,
    ))))?);

    if let Some(host) = options.subagent {
        tools.push(create_subagent_tool(host));
    }

    for tool in tools {
        registry
            .register(tool)
            .map_err(|error| ToolError::new("ERR_TOOL_REGISTER_FAILED", error.message))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::ToolPermission;

    fn temp_workspace(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vlnw-register-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn semua_tool_inti_terdaftar_dengan_permission_benar() {
        let dir = temp_workspace("all");
        let mut registry = ToolRegistry::new();
        let mut options = RegisterOptions::new(&dir);
        options.backups = false;

        register_all_tools(&mut registry, options).unwrap();

        let expected = [
            ("list_files", ToolPermission::Read),
            ("read_file", ToolPermission::Read),
            ("search_text", ToolPermission::Read),
            ("create_file", ToolPermission::Create),
            ("edit_file", ToolPermission::Edit),
            ("apply_patch", ToolPermission::Edit),
            ("delete_file", ToolPermission::Delete),
            ("run_shell", ToolPermission::Shell),
            ("git_status", ToolPermission::GitRead),
            ("git_diff", ToolPermission::GitRead),
            ("git_log", ToolPermission::GitRead),
            ("git_show", ToolPermission::GitRead),
            ("fetch_url", ToolPermission::Network),
            ("open_in_vscode", ToolPermission::Shell),
            ("plan_create", ToolPermission::Read),
            ("plan_update", ToolPermission::Read),
            ("plan_list", ToolPermission::Read),
            ("verify_record", ToolPermission::Read),
            ("final_report", ToolPermission::Read),
        ];

        assert_eq!(registry.list().len(), expected.len());

        for (name, permission) in expected {
            let tool = registry
                .find(name)
                .unwrap_or_else(|| panic!("{name} tidak terdaftar"));
            assert_eq!(tool.permission, permission, "{name}");
        }
    }

    #[test]
    fn subagent_hanya_terdaftar_bila_host_ada() {
        let dir = temp_workspace("subagent");
        let mut registry = ToolRegistry::new();
        let mut options = RegisterOptions::new(&dir);
        options.backups = false;

        register_all_tools(&mut registry, options).unwrap();
        assert!(registry.find("subagent_run").is_none());
    }
}

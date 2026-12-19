// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Planner dan verification workflow.
//!
//! Paritas dengan `src/tools/planner.ts`. Aturan yang ditegakkan:
//! task tidak boleh `completed` tanpa bukti, task `blocked` wajib punya
//! catatan, dan laporan akhir tidak pernah mengklaim verifikasi yang tidak
//! tercatat.
//!
//! `ponytail:` state hanya di memori proses (satu `Planner` per sesi), sama
//! dengan Node. Persistence sesi tetap tugas SessionStore di F4.

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::agent::tools::{ToolDefinition, ToolOutcome};
use crate::agent::types::ToolPermission;
use crate::provider::redact::{redact, truncate};
use crate::tools::input;
use crate::tools::ToolError;

pub const TASK_STATUSES: [&str; 4] = ["pending", "in_progress", "completed", "blocked"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
    Blocked,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Blocked => "blocked",
        }
    }

    pub fn marker(self) -> char {
        match self {
            Self::Pending => ' ',
            Self::InProgress => '~',
            Self::Completed => 'x',
            Self::Blocked => '!',
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "in_progress" => Some(Self::InProgress),
            "completed" => Some(Self::Completed),
            "blocked" => Some(Self::Blocked),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlanTask {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub note: Option<String>,
    pub evidence: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct VerificationRecord {
    pub id: String,
    pub task_id: Option<String>,
    pub command: String,
    pub exit_code: Option<i64>,
    pub ok: bool,
    pub summary: String,
    pub at: String,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub goal: String,
    pub tasks: Vec<PlanTask>,
    pub verifications: Vec<VerificationRecord>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy)]
pub struct PlannerLimits {
    pub max_goal_chars: usize,
    pub max_tasks: usize,
    pub max_title_chars: usize,
    pub max_note_chars: usize,
    pub max_evidence_chars: usize,
    pub max_command_chars: usize,
    pub max_summary_chars: usize,
}

impl Default for PlannerLimits {
    fn default() -> Self {
        Self {
            max_goal_chars: 1_000,
            max_tasks: 50,
            max_title_chars: 200,
            max_note_chars: 1_000,
            max_evidence_chars: 2_000,
            max_command_chars: 1_000,
            max_summary_chars: 2_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannerError {
    pub code: &'static str,
    pub message: String,
}

impl PlannerError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for PlannerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for PlannerError {}

/// Timestamp ISO-8601 UTC dengan milidetik, bentuk sama dengan
/// `Date.prototype.toISOString`.
pub(crate) fn iso_now() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = now.as_secs() as i64;
    let millis = now.subsec_millis();

    let days = seconds.div_euclid(86_400);
    let remainder = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        remainder / 3_600,
        (remainder % 3_600) / 60,
        remainder % 60
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;

    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn clean_text(value: &str, max_chars: usize) -> String {
    truncate(&redact(value.trim(), &[]), max_chars)
}

fn valid_task_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '_'
                || character == '-'
        })
}

#[derive(Debug, Default)]
pub struct Planner {
    limits: PlannerLimits,
    plan: Option<Plan>,
    verification_seq: usize,
}

impl Planner {
    pub fn new(limits: PlannerLimits) -> Self {
        Self {
            limits,
            plan: None,
            verification_seq: 0,
        }
    }

    pub fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()
    }

    pub fn create(
        &mut self,
        goal: &str,
        tasks: &[(Option<String>, String)],
        replace: bool,
    ) -> Result<&Plan, PlannerError> {
        if self.plan.is_some() && !replace {
            return Err(PlannerError::new(
                "ERR_PLAN_EXISTS",
                "Rencana sudah ada; gunakan plan_update/plan_list, atau plan_create dengan replace:true untuk memulai rencana baru.",
            ));
        }

        let goal = clean_text(goal, self.limits.max_goal_chars);
        if goal.is_empty() {
            return Err(PlannerError::new(
                "ERR_PLAN_INVALID",
                "Tujuan rencana tidak boleh kosong.",
            ));
        }

        if tasks.is_empty() {
            return Err(PlannerError::new(
                "ERR_PLAN_INVALID",
                "Rencana memerlukan minimal satu task.",
            ));
        }

        if tasks.len() > self.limits.max_tasks {
            return Err(PlannerError::new(
                "ERR_PLAN_INVALID",
                format!("Jumlah task melebihi batas {}.", self.limits.max_tasks),
            ));
        }

        let timestamp = iso_now();
        let mut seen: Vec<String> = Vec::new();
        let mut plan_tasks: Vec<PlanTask> = Vec::new();

        for (index, (raw_id, raw_title)) in tasks.iter().enumerate() {
            let id = raw_id.clone().unwrap_or_else(|| format!("t{}", index + 1));

            if !valid_task_id(&id) || seen.contains(&id) {
                return Err(PlannerError::new(
                    "ERR_PLAN_INVALID",
                    format!(
                        "ID task \"{id}\" tidak valid atau duplikat (pakai [a-z0-9_-], maks 32)."
                    ),
                ));
            }

            let title = clean_text(raw_title, self.limits.max_title_chars);
            if title.is_empty() {
                return Err(PlannerError::new(
                    "ERR_PLAN_INVALID",
                    format!("Task \"{id}\" harus memiliki judul."),
                ));
            }

            seen.push(id.clone());
            plan_tasks.push(PlanTask {
                id,
                title,
                status: TaskStatus::Pending,
                note: None,
                evidence: None,
                updated_at: timestamp.clone(),
            });
        }

        self.verification_seq = 0;
        self.plan = Some(Plan {
            goal,
            tasks: plan_tasks,
            verifications: Vec::new(),
            created_at: timestamp.clone(),
            updated_at: timestamp,
        });

        Ok(self.plan.as_ref().expect("baru diisi"))
    }

    pub fn update(
        &mut self,
        id: &str,
        status: TaskStatus,
        note: Option<&str>,
        evidence: Option<&str>,
    ) -> Result<&Plan, PlannerError> {
        let plan = self.require_plan()?.clone();

        let index = plan
            .tasks
            .iter()
            .position(|task| task.id == id)
            .ok_or_else(|| {
                PlannerError::new(
                    "ERR_PLAN_TASK_NOT_FOUND",
                    format!("Task \"{id}\" tidak ditemukan."),
                )
            })?;

        let current = &plan.tasks[index];

        let note = match note {
            Some(value) => Some(clean_text(value, self.limits.max_note_chars)),
            None => current.note.clone(),
        };

        let evidence = match evidence {
            Some(value) => Some(clean_text(value, self.limits.max_evidence_chars)),
            None => current.evidence.clone(),
        };

        if status == TaskStatus::Completed && evidence.as_deref().map(str::is_empty).unwrap_or(true)
        {
            return Err(PlannerError::new(
                "ERR_PLAN_EVIDENCE_REQUIRED",
                "Task tidak boleh dinyatakan completed tanpa bukti (field evidence: file, command, atau test yang benar-benar dijalankan).",
            ));
        }

        if status == TaskStatus::Blocked && note.as_deref().map(str::is_empty).unwrap_or(true) {
            return Err(PlannerError::new(
                "ERR_PLAN_NOTE_REQUIRED",
                "Task blocked wajib menyertakan catatan alasan (field note).",
            ));
        }

        let updated_at = iso_now();
        let task_id = current.id.clone();
        let task_title = current.title.clone();
        let mut updated_plan = plan;
        updated_plan.tasks[index] = PlanTask {
            id: task_id,
            title: task_title,
            status,
            note,
            evidence,
            updated_at: updated_at.clone(),
        };
        updated_plan.updated_at = updated_at;

        self.plan = Some(updated_plan);
        Ok(self.plan.as_ref().expect("baru diisi"))
    }

    pub fn record_verification(
        &mut self,
        task_id: Option<&str>,
        command: &str,
        exit_code: Option<i64>,
        ok: bool,
        summary: Option<&str>,
    ) -> Result<VerificationRecord, PlannerError> {
        let plan = self.require_plan()?.clone();

        if let Some(task_id) = task_id {
            if !plan.tasks.iter().any(|task| task.id == task_id) {
                return Err(PlannerError::new(
                    "ERR_PLAN_TASK_NOT_FOUND",
                    format!("Task \"{task_id}\" tidak ditemukan."),
                ));
            }
        }

        let command = clean_text(command, self.limits.max_command_chars);
        if command.is_empty() {
            return Err(PlannerError::new(
                "ERR_PLAN_INVALID",
                "Command verifikasi tidak boleh kosong.",
            ));
        }

        self.verification_seq += 1;
        let record = VerificationRecord {
            id: format!("v{}", self.verification_seq),
            task_id: task_id.map(str::to_string),
            command,
            exit_code,
            ok,
            summary: clean_text(summary.unwrap_or(""), self.limits.max_summary_chars),
            at: iso_now(),
        };

        let mut updated_plan = plan;
        updated_plan.verifications.push(record.clone());
        updated_plan.updated_at = record.at.clone();
        self.plan = Some(updated_plan);

        Ok(record)
    }

    pub fn render(&self) -> Result<String, PlannerError> {
        let plan = self.require_plan()?;
        let counts = count_statuses(&plan.tasks);

        let mut lines = vec![
            format!("# Rencana: {}", plan.goal),
            format!(
                "Status: {}/{} selesai{}{}{}",
                counts.completed,
                plan.tasks.len(),
                if counts.blocked > 0 {
                    format!(", {} blocked", counts.blocked)
                } else {
                    String::new()
                },
                if counts.in_progress > 0 {
                    format!(", {} dikerjakan", counts.in_progress)
                } else {
                    String::new()
                },
                if counts.pending > 0 {
                    format!(", {} pending", counts.pending)
                } else {
                    String::new()
                },
            ),
            String::new(),
            "## Task".to_string(),
        ];

        for task in &plan.tasks {
            let mut line = format!(
                "- [{}] {} ({}): {}",
                task.status.marker(),
                task.id,
                task.status.as_str(),
                task.title
            );

            if let Some(evidence) = task.evidence.as_deref().filter(|value| !value.is_empty()) {
                line.push_str(&format!(" — bukti: {evidence}"));
            }

            if let Some(note) = task.note.as_deref().filter(|value| !value.is_empty()) {
                line.push_str(&format!(" — catatan: {note}"));
            }

            lines.push(line);
        }

        if !plan.verifications.is_empty() {
            lines.push(String::new());
            lines.push("## Verifikasi".to_string());

            for record in &plan.verifications {
                let target = record
                    .task_id
                    .as_deref()
                    .map(|id| format!(" [{id}]"))
                    .unwrap_or_default();

                lines.push(format!(
                    "- {}{target} `{}` → exit {} ({}){}",
                    record.id,
                    record.command,
                    record
                        .exit_code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "null".to_string()),
                    if record.ok { "ok" } else { "gagal" },
                    if record.summary.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", record.summary)
                    }
                ));
            }
        }

        Ok(lines.join("\n"))
    }

    pub fn final_report(&self, summary: Option<&str>) -> Result<String, PlannerError> {
        let plan = self.require_plan()?;
        let counts = count_statuses(&plan.tasks);

        let mut lines = vec![
            "# Laporan akhir".to_string(),
            format!("Tujuan: {}", plan.goal),
            String::new(),
        ];

        if let Some(summary) = summary.filter(|value| !value.trim().is_empty()) {
            lines.push(clean_text(summary, 2_000));
            lines.push(String::new());
        }

        lines.push(format!(
            "Status task: {}/{} selesai.",
            counts.completed,
            plan.tasks.len()
        ));
        lines.push(String::new());
        lines.push("## Task".to_string());

        for task in &plan.tasks {
            let mut line = format!("- [{}] {}", task.status.as_str(), task.title);

            if let Some(evidence) = &task.evidence {
                line.push_str(&format!(" — bukti: {evidence}"));
            }

            if let Some(note) = &task.note {
                line.push_str(&format!(" — catatan: {note}"));
            }

            lines.push(line);
        }

        lines.push(String::new());
        lines.push("## Verifikasi".to_string());

        if plan.verifications.is_empty() {
            lines.push(
                "- Belum ada verifikasi yang tercatat (verify_record belum dipanggil).".to_string(),
            );
        } else {
            for record in &plan.verifications {
                lines.push(format!(
                    "- `{}` → exit {} ({}){}",
                    record.command,
                    record
                        .exit_code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "null".to_string()),
                    if record.ok { "ok" } else { "gagal" },
                    if record.summary.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", record.summary)
                    }
                ));
            }
        }

        let mut warnings: Vec<String> = Vec::new();

        if counts.completed > 0 && !plan.verifications.iter().any(|record| record.ok) {
            warnings.push(
                "Ada task selesai tetapi belum ada verifikasi sukses tercatat; jalankan test/command dan catat lewat verify_record.".to_string(),
            );
        }

        if counts.completed < plan.tasks.len() {
            warnings.push(format!(
                "{} task belum selesai; jangan klaim seluruh pekerjaan selesai.",
                plan.tasks.len() - counts.completed
            ));
        }

        if !warnings.is_empty() {
            lines.push(String::new());
            lines.push("## Peringatan".to_string());
            for warning in warnings {
                lines.push(format!("- {warning}"));
            }
        }

        Ok(lines.join("\n"))
    }

    fn require_plan(&self) -> Result<&Plan, PlannerError> {
        self.plan.as_ref().ok_or_else(|| {
            PlannerError::new(
                "ERR_PLAN_MISSING",
                "Belum ada rencana; panggil plan_create terlebih dahulu.",
            )
        })
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct StatusCounts {
    pending: usize,
    in_progress: usize,
    completed: usize,
    blocked: usize,
}

fn count_statuses(tasks: &[PlanTask]) -> StatusCounts {
    let mut counts = StatusCounts::default();

    for task in tasks {
        match task.status {
            TaskStatus::Pending => counts.pending += 1,
            TaskStatus::InProgress => counts.in_progress += 1,
            TaskStatus::Completed => counts.completed += 1,
            TaskStatus::Blocked => counts.blocked += 1,
        }
    }

    counts
}

fn outcome(output: Result<String, PlannerError>) -> ToolOutcome {
    match output {
        Ok(text) => ToolOutcome {
            output: text,
            is_error: false,
        },
        Err(error) => ToolOutcome {
            output: error.message,
            is_error: true,
        },
    }
}

fn reject_unknown_object(input: &Value) -> bool {
    input.is_object()
}

/// Lima tool planner yang berbagi satu state.
pub fn create_planner_tools(
    planner: Arc<Mutex<Planner>>,
) -> Result<Vec<ToolDefinition>, ToolError> {
    let mut tools = Vec::new();

    tools.push(ToolDefinition::new(
        "plan_create",
        "Membuat rencana tugas berstatus (pending/in_progress/completed/blocked). Untuk tugas sederhana tidak wajib.",
        json!({
            "type": "object",
            "properties": {
                "goal": { "type": "string", "minLength": 1, "maxLength": 1000 },
                "tasks": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 50,
                    "items": {
                        "type": ["string", "object"],
                        "properties": {
                            "id": { "type": "string", "minLength": 1, "maxLength": 32 },
                            "title": { "type": "string", "minLength": 1, "maxLength": 200 },
                        },
                        "required": ["title"],
                        "additionalProperties": false,
                    },
                },
                "replace": { "type": "boolean" },
            },
            "required": ["goal", "tasks"],
            "additionalProperties": false,
        }),
        ToolPermission::Read,
        {
            let planner = planner.clone();
            move |input, _context| {
                let planner = planner.clone();
                Box::pin(async move {
                    if !reject_unknown_object(&input) {
                        return Ok(ToolOutcome {
                            output: "Field \"goal\" wajib diisi.".to_string(),
                            is_error: true,
                        });
                    }

                    let result = (|| -> Result<String, PlannerError> {
                        let goal = input::string(&input, "goal")
                            .map_err(|error| PlannerError::new(error.code, error.message))?;
                        let replace = input::optional_bool(&input, "replace")
                            .map_err(|error| PlannerError::new(error.code, error.message))?
                            .unwrap_or(false);

                        let tasks = parse_tasks(&input)?;
                        let mut guard = planner
                            .lock()
                            .map_err(|_| PlannerError::new("ERR_PLAN_INVALID", "State planner rusak."))?;
                        guard.create(&goal, &tasks, replace)?;
                        guard.render()
                    })();

                    Ok(outcome(result))
                })
            }
        },
    ));

    tools.push(ToolDefinition::new(
        "plan_update",
        "Mengubah status task. Status completed WAJIB menyertakan evidence (file/command/test nyata); blocked WAJIB menyertakan note.",
        json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "minLength": 1, "maxLength": 32 },
                "status": { "type": "string", "enum": TASK_STATUSES },
                "note": { "type": "string", "maxLength": 1000 },
                "evidence": { "type": "string", "maxLength": 2000 },
            },
            "required": ["id", "status"],
            "additionalProperties": false,
        }),
        ToolPermission::Read,
        {
            let planner = planner.clone();
            move |input, _context| {
                let planner = planner.clone();
                Box::pin(async move {
                    let result = (|| -> Result<String, PlannerError> {
                        let id = input::string(&input, "id")
                            .map_err(|error| PlannerError::new(error.code, error.message))?;
                        let status_text = input::string(&input, "status")
                            .map_err(|error| PlannerError::new(error.code, error.message))?;
                        let status = TaskStatus::parse(&status_text).ok_or_else(|| {
                            PlannerError::new("ERR_TOOL_INPUT_INVALID", "Status task tidak valid.")
                        })?;

                        let note = input::optional_string(&input, "note")
                            .map_err(|error| PlannerError::new(error.code, error.message))?;
                        let evidence = input::optional_string(&input, "evidence")
                            .map_err(|error| PlannerError::new(error.code, error.message))?;

                        let mut guard = planner
                            .lock()
                            .map_err(|_| PlannerError::new("ERR_PLAN_INVALID", "State planner rusak."))?;
                        guard.update(&id, status, note.as_deref(), evidence.as_deref())?;
                        guard.render()
                    })();

                    Ok(outcome(result))
                })
            }
        },
    ));

    tools.push(ToolDefinition::new(
        "plan_list",
        "Menampilkan rencana saat ini beserta status task dan catatan verifikasi.",
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false,
        }),
        ToolPermission::Read,
        {
            let planner = planner.clone();
            move |_input, _context| {
                let planner = planner.clone();
                Box::pin(async move {
                    let guard = planner.lock();
                    let result = match guard {
                        Ok(guard) => guard.render(),
                        Err(_) => Err(PlannerError::new(
                            "ERR_PLAN_INVALID",
                            "State planner rusak.",
                        )),
                    };

                    Ok(outcome(result))
                })
            }
        },
    ));

    tools.push(ToolDefinition::new(
        "verify_record",
        "Mencatat hasil verifikasi nyata (command, exit code, ringkasan output). Panggil setelah menjalankan test/command.",
        json!({
            "type": "object",
            "properties": {
                "taskId": { "type": "string", "minLength": 1, "maxLength": 32 },
                "command": { "type": "string", "minLength": 1, "maxLength": 1000 },
                "exitCode": { "type": ["integer", "null"] },
                "ok": { "type": "boolean" },
                "summary": { "type": "string", "maxLength": 2000 },
            },
            "required": ["command", "ok"],
            "additionalProperties": false,
        }),
        ToolPermission::Read,
        {
            let planner = planner.clone();
            move |input, _context| {
                let planner = planner.clone();
                Box::pin(async move {
                    let result = (|| -> Result<String, PlannerError> {
                        let task_id = input::optional_string(&input, "taskId")
                            .map_err(|error| PlannerError::new(error.code, error.message))?;
                        let command = input::string(&input, "command")
                            .map_err(|error| PlannerError::new(error.code, error.message))?;
                        let ok = input::optional_bool(&input, "ok")
                            .map_err(|error| PlannerError::new(error.code, error.message))?
                            .ok_or_else(|| {
                                PlannerError::new("ERR_TOOL_INPUT_INVALID", "Field \"ok\" harus boolean.")
                            })?;
                        let summary = input::optional_string(&input, "summary")
                            .map_err(|error| PlannerError::new(error.code, error.message))?;

                        let exit_code = match input.get("exitCode") {
                            None | Some(Value::Null) => None,
                            Some(Value::Number(number)) => Some(number.as_i64().ok_or_else(|| {
                                PlannerError::new(
                                    "ERR_TOOL_INPUT_INVALID",
                                    "Field \"exitCode\" harus integer atau null.",
                                )
                            })?),
                            Some(_) => {
                                return Err(PlannerError::new(
                                    "ERR_TOOL_INPUT_INVALID",
                                    "Field \"exitCode\" harus integer atau null.",
                                ))
                            }
                        };

                        let mut guard = planner
                            .lock()
                            .map_err(|_| PlannerError::new("ERR_PLAN_INVALID", "State planner rusak."))?;

                        let record = guard.record_verification(
                            task_id.as_deref(),
                            &command,
                            exit_code,
                            ok,
                            summary.as_deref(),
                        )?;

                        Ok(format!(
                            "Verifikasi {} dicatat: `{}` exit {} ({}).\n{}",
                            record.id,
                            record.command,
                            record
                                .exit_code
                                .map(|code| code.to_string())
                                .unwrap_or_else(|| "null".to_string()),
                            if record.ok { "ok" } else { "gagal" },
                            guard.render()?
                        ))
                    })();

                    Ok(outcome(result))
                })
            }
        },
    ));

    tools.push(ToolDefinition::new(
        "final_report",
        "Menyusun laporan akhir dari rencana dan verifikasi tercatat, termasuk peringatan bila ada yang belum terbukti.",
        json!({
            "type": "object",
            "properties": {
                "summary": { "type": "string", "maxLength": 2000 },
            },
            "additionalProperties": false,
        }),
        ToolPermission::Read,
        {
            let planner = planner.clone();
            move |input, _context| {
                let planner = planner.clone();
                Box::pin(async move {
                    let result = (|| -> Result<String, PlannerError> {
                        let summary = input::optional_string(&input, "summary")
                            .map_err(|error| PlannerError::new(error.code, error.message))?;

                        let guard = planner
                            .lock()
                            .map_err(|_| PlannerError::new("ERR_PLAN_INVALID", "State planner rusak."))?;

                        guard.final_report(summary.as_deref())
                    })();

                    Ok(outcome(result))
                })
            }
        },
    ));

    Ok(tools)
}

/// Task boleh berupa string atau objek `{title, id?}`.
fn parse_tasks(input: &Value) -> Result<Vec<(Option<String>, String)>, PlannerError> {
    let Some(value) = input.get("tasks") else {
        return Err(PlannerError::new(
            "ERR_TOOL_INPUT_INVALID",
            "Field \"tasks\" harus berupa array.",
        ));
    };

    let Some(items) = value.as_array() else {
        return Err(PlannerError::new(
            "ERR_TOOL_INPUT_INVALID",
            "Field \"tasks\" harus berupa array.",
        ));
    };

    let mut tasks = Vec::new();

    for (index, entry) in items.iter().enumerate() {
        match entry {
            Value::String(title) => tasks.push((None, title.clone())),
            Value::Object(record) => {
                let Some(Value::String(title)) = record.get("title") else {
                    return Err(PlannerError::new(
                        "ERR_TOOL_INPUT_INVALID",
                        format!("Task ke-{}: field \"title\" harus string.", index + 1),
                    ));
                };

                let id = match record.get("id") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(id)) => Some(id.clone()),
                    Some(_) => {
                        return Err(PlannerError::new(
                            "ERR_TOOL_INPUT_INVALID",
                            format!("Task ke-{}: field \"id\" harus string.", index + 1),
                        ))
                    }
                };

                tasks.push((id, title.clone()));
            }
            _ => {
                return Err(PlannerError::new(
                    "ERR_TOOL_INPUT_INVALID",
                    format!(
                        "Task ke-{} harus berupa string atau objek {{title, id?}}.",
                        index + 1
                    ),
                ))
            }
        }
    }

    Ok(tasks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planner() -> Planner {
        Planner::new(PlannerLimits::default())
    }

    fn tasks(items: &[&str]) -> Vec<(Option<String>, String)> {
        items
            .iter()
            .map(|title| (None, (*title).to_string()))
            .collect()
    }

    #[test]
    fn create_menolak_rencana_ganda_tanpa_replace() {
        let mut planner = planner();
        planner.create("tujuan", &tasks(&["satu"]), false).unwrap();

        let error = planner.create("lain", &tasks(&["dua"]), false).unwrap_err();
        assert_eq!(error.code, "ERR_PLAN_EXISTS");

        planner.create("lain", &tasks(&["dua"]), true).unwrap();
        assert_eq!(planner.plan().unwrap().goal, "lain");
    }

    #[test]
    fn create_menolak_tujuan_kosong_dan_task_kosong() {
        let mut planner = planner();
        assert_eq!(
            planner
                .create("   ", &tasks(&["a"]), false)
                .unwrap_err()
                .code,
            "ERR_PLAN_INVALID"
        );
        assert_eq!(
            planner.create("tujuan", &[], false).unwrap_err().code,
            "ERR_PLAN_INVALID"
        );
    }

    #[test]
    fn id_duplikat_dan_tidak_valid_ditolak() {
        let mut planner = planner();
        let duplicate = vec![
            (Some("a".to_string()), "satu".to_string()),
            (Some("a".to_string()), "dua".to_string()),
        ];
        assert_eq!(
            planner
                .create("tujuan", &duplicate, false)
                .unwrap_err()
                .code,
            "ERR_PLAN_INVALID"
        );

        let upper = vec![(Some("A".to_string()), "satu".to_string())];
        assert_eq!(
            planner.create("tujuan", &upper, false).unwrap_err().code,
            "ERR_PLAN_INVALID"
        );
    }

    #[test]
    fn completed_wajib_bukti_dan_blocked_wajib_catatan() {
        let mut planner = planner();
        planner.create("tujuan", &tasks(&["satu"]), false).unwrap();

        assert_eq!(
            planner
                .update("t1", TaskStatus::Completed, None, None)
                .unwrap_err()
                .code,
            "ERR_PLAN_EVIDENCE_REQUIRED"
        );

        assert_eq!(
            planner
                .update("t1", TaskStatus::Blocked, None, None)
                .unwrap_err()
                .code,
            "ERR_PLAN_NOTE_REQUIRED"
        );

        planner
            .update("t1", TaskStatus::Completed, None, Some("cargo test lulus"))
            .unwrap();
        assert_eq!(
            planner.plan().unwrap().tasks[0].status,
            TaskStatus::Completed
        );
    }

    #[test]
    fn update_task_tidak_dikenal_ditolak() {
        let mut planner = planner();
        planner.create("tujuan", &tasks(&["satu"]), false).unwrap();

        assert_eq!(
            planner
                .update("t9", TaskStatus::InProgress, None, None)
                .unwrap_err()
                .code,
            "ERR_PLAN_TASK_NOT_FOUND"
        );
    }

    #[test]
    fn verifikasi_mendapat_id_berurutan() {
        let mut planner = planner();
        planner.create("tujuan", &tasks(&["satu"]), false).unwrap();

        let first = planner
            .record_verification(Some("t1"), "cargo test", Some(0), true, Some("ok"))
            .unwrap();
        let second = planner
            .record_verification(None, "cargo build", Some(1), false, None)
            .unwrap();

        assert_eq!(first.id, "v1");
        assert_eq!(second.id, "v2");
        assert_eq!(planner.plan().unwrap().verifications.len(), 2);
    }

    #[test]
    fn verifikasi_task_tidak_dikenal_ditolak() {
        let mut planner = planner();
        planner.create("tujuan", &tasks(&["satu"]), false).unwrap();

        assert_eq!(
            planner
                .record_verification(Some("t9"), "cargo test", Some(0), true, None)
                .unwrap_err()
                .code,
            "ERR_PLAN_TASK_NOT_FOUND"
        );
    }

    #[test]
    fn tanpa_rencana_semua_operasi_gagal() {
        let mut planner = planner();
        assert_eq!(planner.render().unwrap_err().code, "ERR_PLAN_MISSING");
        assert_eq!(
            planner.final_report(None).unwrap_err().code,
            "ERR_PLAN_MISSING"
        );
        assert_eq!(
            planner
                .record_verification(None, "x", Some(0), true, None)
                .unwrap_err()
                .code,
            "ERR_PLAN_MISSING"
        );
    }

    #[test]
    fn render_menampilkan_status_dan_bukti() {
        let mut planner = planner();
        planner
            .create("tujuan besar", &tasks(&["satu", "dua"]), false)
            .unwrap();
        planner
            .update("t1", TaskStatus::Completed, None, Some("cargo test"))
            .unwrap();
        planner
            .record_verification(Some("t1"), "cargo test", Some(0), true, Some("12 lulus"))
            .unwrap();

        let text = planner.render().unwrap();

        assert!(text.starts_with("# Rencana: tujuan besar"), "{text}");
        assert!(text.contains("Status: 1/2 selesai, 1 pending"), "{text}");
        assert!(
            text.contains("- [x] t1 (completed): satu — bukti: cargo test"),
            "{text}"
        );
        assert!(text.contains("- [ ] t2 (pending): dua"), "{text}");
        assert!(text.contains("## Verifikasi"), "{text}");
        assert!(
            text.contains("- v1 [t1] `cargo test` → exit 0 (ok) — 12 lulus"),
            "{text}"
        );
    }

    #[test]
    fn final_report_memperingatkan_saat_belum_terbukti() {
        let mut planner = planner();
        planner
            .create("tujuan", &tasks(&["satu", "dua"]), false)
            .unwrap();
        planner
            .update("t1", TaskStatus::Completed, None, Some("file dibuat"))
            .unwrap();

        let text = planner.final_report(None).unwrap();

        assert!(text.contains("Status task: 1/2 selesai."), "{text}");
        assert!(
            text.contains("Belum ada verifikasi yang tercatat"),
            "{text}"
        );
        assert!(
            text.contains("Ada task selesai tetapi belum ada verifikasi sukses tercatat"),
            "{text}"
        );
        assert!(
            text.contains("1 task belum selesai; jangan klaim"),
            "{text}"
        );
    }

    #[test]
    fn final_report_tanpa_peringatan_saat_semua_terbukti() {
        let mut planner = planner();
        planner.create("tujuan", &tasks(&["satu"]), false).unwrap();
        planner
            .update("t1", TaskStatus::Completed, None, Some("cargo test"))
            .unwrap();
        planner
            .record_verification(Some("t1"), "cargo test", Some(0), true, None)
            .unwrap();

        let text = planner.final_report(Some("ringkasan")).unwrap();

        assert!(text.contains("ringkasan"), "{text}");
        assert!(!text.contains("## Peringatan"), "{text}");
    }

    #[test]
    fn timestamp_berbentuk_iso8601() {
        let text = iso_now();
        assert_eq!(text.len(), 24, "{text}");
        assert!(text.ends_with('Z'), "{text}");
        assert_eq!(&text[4..5], "-");
        assert_eq!(&text[10..11], "T");
    }
}

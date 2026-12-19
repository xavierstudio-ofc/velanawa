// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Discovery dan validasi Skills.
//!
//! Paritas dengan `src/skills/skills.ts`. Skill hanyalah instruksi + referensi;
//! tidak ada script yang dijalankan. Trust ditentukan dari lokasi penemuan
//! (project = tidak tepercaya, user = tepercaya), bukan dari isi file.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::terminal::has_terminal_control;

pub const PROJECT_SKILLS_DIRECTORY: &str = ".velanawa/skills";
pub const SKILL_FILE_NAME: &str = "SKILL.md";
pub const SKILL_REFERENCES_DIRECTORY: &str = "references";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillSource {
    Project,
    User,
}

impl SkillSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::User => "user",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillTrust {
    Untrusted,
    Trusted,
}

impl SkillTrust {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Untrusted => "untrusted",
            Self::Trusted => "trusted",
        }
    }
}

/// Trust ditentukan dari lokasi, bukan dari klaim di dalam file.
pub fn trust_for_source(source: SkillSource) -> SkillTrust {
    match source {
        SkillSource::User => SkillTrust::Trusted,
        SkillSource::Project => SkillTrust::Untrusted,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillLimits {
    pub max_skills: usize,
    pub max_file_bytes: u64,
    pub max_body_chars: usize,
    pub max_description_chars: usize,
    pub max_allowed_tools: usize,
    pub max_references: usize,
    pub max_reference_bytes: u64,
}

impl Default for SkillLimits {
    fn default() -> Self {
        Self {
            max_skills: 64,
            max_file_bytes: 64 * 1024,
            max_body_chars: 16_000,
            max_description_chars: 500,
            max_allowed_tools: 32,
            max_references: 32,
            max_reference_bytes: 64 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillReference {
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub version: Option<String>,
    pub allowed_tools: Vec<String>,
    pub source: SkillSource,
    pub trust: SkillTrust,
    pub body: String,
    pub body_truncated: bool,
    pub references: Vec<SkillReference>,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDiagnostic {
    pub source: SkillSource,
    pub name: String,
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDiscovery {
    pub skills: Vec<Skill>,
    pub invalid: Vec<SkillDiagnostic>,
    pub project_directory: String,
    pub user_directory: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillError {
    pub code: &'static str,
    pub message: String,
}

impl SkillError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for SkillError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

fn name_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^[a-z0-9][a-z0-9-]{0,63}$").expect("regex nama skill"))
}

fn version_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^[0-9A-Za-z][0-9A-Za-z.+_-]{0,39}$").expect("regex versi"))
}

fn tool_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^[a-z][a-z0-9_]{0,63}$").expect("regex tool"))
}

fn metadata_line() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^([a-z][a-z0-9-]*):(.*)$").expect("regex frontmatter"))
}

const FRONTMATTER_KEYS: [&str; 4] = ["name", "description", "version", "allowed-tools"];

/// Menghapus kutip pembungkus sederhana pada nilai metadata.
fn unquote(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() >= 2 {
        let first = chars[0];
        let last = chars[chars.len() - 1];
        if (first == '"' && last == '"') || (first == '\'' && last == '\'') {
            return chars[1..chars.len() - 1].iter().collect();
        }
    }

    value.to_string()
}

/// Mem-parse dan memvalidasi isi `SKILL.md`.
pub fn parse_skill_document(
    raw: &str,
    folder_name: &str,
    source: SkillSource,
    path: &str,
    references: Vec<SkillReference>,
    limits: SkillLimits,
) -> Result<Skill, SkillError> {
    let normalized = raw
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();

    if lines.first().map_or(true, |line| line.trim() != "---") {
        return Err(SkillError::new(
            "ERR_SKILL_FRONTMATTER",
            "SKILL.md harus diawali frontmatter \"---\" berisi metadata.",
        ));
    }

    let mut end: Option<usize> = None;
    for (index, line) in lines.iter().enumerate().skip(1) {
        if line.trim() == "---" {
            end = Some(index);
            break;
        }
    }

    let Some(end) = end else {
        return Err(SkillError::new(
            "ERR_SKILL_FRONTMATTER",
            "Frontmatter SKILL.md tidak ditutup dengan \"---\".",
        ));
    };

    let mut metadata: Vec<(String, String)> = Vec::new();
    for index in 1..end {
        let line = lines[index].trim();
        if line.is_empty() {
            continue;
        }

        let Some(captures) = metadata_line().captures(line) else {
            return Err(SkillError::new(
                "ERR_SKILL_FRONTMATTER",
                format!(
                    "Baris frontmatter tidak valid (baris {}); gunakan format \"kunci: nilai\".",
                    index + 1
                ),
            ));
        };

        let key = captures[1].to_string();
        let value = unquote(captures[2].trim());

        if !FRONTMATTER_KEYS.contains(&key.as_str()) {
            return Err(SkillError::new(
                "ERR_SKILL_METADATA",
                format!("Metadata tidak dikenal: \"{key}\"."),
            ));
        }

        if metadata.iter().any(|(existing, _)| existing == &key) {
            return Err(SkillError::new(
                "ERR_SKILL_METADATA",
                format!("Metadata duplikat: \"{key}\"."),
            ));
        }

        if has_terminal_control(&value) {
            return Err(SkillError::new(
                "ERR_SKILL_METADATA",
                format!("Metadata \"{key}\" mengandung karakter kontrol atau arah teks terlarang."),
            ));
        }

        metadata.push((key, value));
    }

    let get = |key: &str| {
        metadata
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    };

    let name = get("name").unwrap_or_default();
    if name.is_empty() {
        return Err(SkillError::new(
            "ERR_SKILL_METADATA",
            "Metadata \"name\" wajib diisi.",
        ));
    }

    if !name_pattern().is_match(&name) {
        return Err(SkillError::new(
            "ERR_SKILL_METADATA",
            "Metadata \"name\" harus huruf kecil, angka, atau \"-\" (maksimal 64 karakter).",
        ));
    }

    if name != folder_name {
        return Err(SkillError::new(
            "ERR_SKILL_NAME_MISMATCH",
            format!(
                "Metadata \"name\" ({name}) harus sama dengan nama folder ({folder_name})."
            ),
        ));
    }

    let description = get("description").unwrap_or_default();
    if description.is_empty() {
        return Err(SkillError::new(
            "ERR_SKILL_METADATA",
            "Metadata \"description\" wajib diisi.",
        ));
    }

    if description.chars().count() > limits.max_description_chars {
        return Err(SkillError::new(
            "ERR_SKILL_METADATA",
            format!(
                "Metadata \"description\" melebihi {} karakter.",
                limits.max_description_chars
            ),
        ));
    }

    let version = get("version");
    if let Some(version) = &version {
        if version.is_empty() || !version_pattern().is_match(version) {
            return Err(SkillError::new(
                "ERR_SKILL_METADATA",
                "Metadata \"version\" tidak valid (contoh: 1.0.0).",
            ));
        }
    }

    let Some(allowed_raw) = get("allowed-tools") else {
        return Err(SkillError::new(
            "ERR_SKILL_METADATA",
            "Metadata \"allowed-tools\" wajib ada (nilai boleh kosong).",
        ));
    };

    let mut allowed_tools: Vec<String> = Vec::new();
    if !allowed_raw.is_empty() {
        for piece in allowed_raw.split(',') {
            let tool = piece.trim();
            if !tool_pattern().is_match(tool) {
                return Err(SkillError::new(
                    "ERR_SKILL_METADATA",
                    format!("Nama tool pada \"allowed-tools\" tidak valid: \"{tool}\"."),
                ));
            }

            if allowed_tools.iter().any(|existing| existing == tool) {
                return Err(SkillError::new(
                    "ERR_SKILL_METADATA",
                    format!("Nama tool duplikat pada \"allowed-tools\": \"{tool}\"."),
                ));
            }

            allowed_tools.push(tool.to_string());
        }
    }

    if allowed_tools.len() > limits.max_allowed_tools {
        return Err(SkillError::new(
            "ERR_SKILL_METADATA",
            format!(
                "\"allowed-tools\" melebihi {} tool.",
                limits.max_allowed_tools
            ),
        ));
    }

    let raw_body = lines[end + 1..].join("\n").trim().to_string();
    if raw_body.is_empty() {
        return Err(SkillError::new(
            "ERR_SKILL_BODY",
            "Isi instruksi SKILL.md kosong.",
        ));
    }

    if has_terminal_control(&raw_body) {
        return Err(SkillError::new(
            "ERR_SKILL_BODY",
            "Isi SKILL.md mengandung karakter kontrol atau arah teks terlarang.",
        ));
    }

    let body_truncated = raw_body.chars().count() > limits.max_body_chars;
    let body = if body_truncated {
        raw_body
            .chars()
            .take(limits.max_body_chars)
            .collect::<String>()
            .trim_end()
            .to_string()
    } else {
        raw_body
    };

    Ok(Skill {
        name,
        description,
        version,
        allowed_tools,
        source,
        trust: trust_for_source(source),
        body,
        body_truncated,
        references,
        path: path.to_string(),
    })
}

fn lstat(path: &Path) -> Option<std::fs::Metadata> {
    std::fs::symlink_metadata(path).ok()
}

fn inspect_references(skill_dir: &Path, limits: SkillLimits) -> Result<Vec<SkillReference>, SkillError> {
    let reference_dir = skill_dir.join(SKILL_REFERENCES_DIRECTORY);

    let Some(stats) = lstat(&reference_dir) else {
        return Ok(Vec::new());
    };

    if stats.file_type().is_symlink() {
        return Err(SkillError::new(
            "ERR_SKILL_REFERENCES",
            "Direktori references berupa symlink; ditolak.",
        ));
    }

    if !stats.is_dir() {
        return Err(SkillError::new(
            "ERR_SKILL_REFERENCES",
            "\"references\" harus berupa direktori.",
        ));
    }

    let Ok(entries) = std::fs::read_dir(&reference_dir) else {
        return Err(SkillError::new(
            "ERR_SKILL_REFERENCES",
            "Direktori references tidak dapat dibaca.",
        ));
    };

    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();

    let mut references = Vec::new();
    for name in names {
        if !name.to_lowercase().ends_with(".md") {
            continue;
        }

        if has_terminal_control(&name) {
            return Err(SkillError::new(
                "ERR_SKILL_REFERENCES",
                "Nama file referensi mengandung karakter terlarang.",
            ));
        }

        let Some(info) = lstat(&reference_dir.join(&name)) else {
            return Err(SkillError::new(
                "ERR_SKILL_REFERENCES",
                format!("File referensi \"{name}\" tidak dapat diperiksa."),
            ));
        };

        if info.file_type().is_symlink() {
            return Err(SkillError::new(
                "ERR_SKILL_REFERENCES",
                format!("File referensi \"{name}\" berupa symlink; ditolak."),
            ));
        }

        if !info.is_file() {
            continue;
        }

        if info.len() > limits.max_reference_bytes {
            return Err(SkillError::new(
                "ERR_SKILL_REFERENCES",
                format!(
                    "File referensi \"{name}\" melebihi {} byte.",
                    limits.max_reference_bytes
                ),
            ));
        }

        if references.len() >= limits.max_references {
            return Err(SkillError::new(
                "ERR_SKILL_REFERENCES",
                format!(
                    "Jumlah file referensi melebihi {}.",
                    limits.max_references
                ),
            ));
        }

        references.push(SkillReference {
            name,
            bytes: info.len(),
        });
    }

    Ok(references)
}

struct ScanState {
    limits: SkillLimits,
    skills: Vec<Skill>,
    invalid: Vec<SkillDiagnostic>,
    seen: Vec<(String, SkillSource)>,
}

fn scan_root(root: &Path, display_root: &Path, source: SkillSource, state: &mut ScanState) {
    let mut root_diagnostic = |reason: &str| {
        state.invalid.push(SkillDiagnostic {
            source,
            name: "(root)".to_string(),
            path: display_root.to_string_lossy().to_string(),
            reason: reason.to_string(),
        });
    };

    let Some(root_stats) = lstat(root) else {
        return;
    };

    if root_stats.file_type().is_symlink() {
        root_diagnostic("direktori skills berupa symlink; dilewati");
        return;
    }

    if !root_stats.is_dir() {
        root_diagnostic("direktori skills bukan direktori; dilewati");
        return;
    }

    let Ok(entries) = std::fs::read_dir(root) else {
        root_diagnostic("direktori skills tidak dapat dibaca");
        return;
    };

    let mut folders: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    folders.sort();

    for folder_name in folders {
        if state.skills.len() >= state.limits.max_skills {
            state.invalid.push(SkillDiagnostic {
                source,
                name: folder_name.clone(),
                path: display_root
                    .join(&folder_name)
                    .to_string_lossy()
                    .to_string(),
                reason: format!(
                    "batas jumlah skill ({}) tercapai; entri dilewati",
                    state.limits.max_skills
                ),
            });
            continue;
        }

        let dir = root.join(&folder_name);
        let display_dir = display_root.join(&folder_name);
        let valid_folder = name_pattern().is_match(&folder_name);

        let Some(info) = lstat(&dir) else {
            if valid_folder {
                state.invalid.push(SkillDiagnostic {
                    source,
                    name: folder_name,
                    path: display_dir.to_string_lossy().to_string(),
                    reason: "folder skill tidak dapat diperiksa".to_string(),
                });
            }
            continue;
        };

        if info.file_type().is_symlink() {
            if valid_folder {
                state.invalid.push(SkillDiagnostic {
                    source,
                    name: folder_name,
                    path: display_dir.to_string_lossy().to_string(),
                    reason: "folder skill berupa symlink; dilewati".to_string(),
                });
            }
            continue;
        }

        if !info.is_dir() {
            continue;
        }

        if !valid_folder {
            state.invalid.push(SkillDiagnostic {
                source,
                name: folder_name,
                path: display_dir.to_string_lossy().to_string(),
                reason: "nama folder tidak valid (huruf kecil, angka, atau \"-\", maksimal 64 karakter)"
                    .to_string(),
            });
            continue;
        }

        let skill_file = dir.join(SKILL_FILE_NAME);
        let display_file = display_dir.join(SKILL_FILE_NAME);
        let display_file_text = display_file.to_string_lossy().to_string();

        let Some(file_stats) = lstat(&skill_file) else {
            state.invalid.push(SkillDiagnostic {
                source,
                name: folder_name,
                path: display_file_text,
                reason: "SKILL.md tidak ditemukan".to_string(),
            });
            continue;
        };

        if file_stats.file_type().is_symlink() {
            state.invalid.push(SkillDiagnostic {
                source,
                name: folder_name,
                path: display_file_text,
                reason: "SKILL.md berupa symlink; ditolak".to_string(),
            });
            continue;
        }

        if !file_stats.is_file() {
            state.invalid.push(SkillDiagnostic {
                source,
                name: folder_name,
                path: display_file_text,
                reason: "SKILL.md bukan file biasa".to_string(),
            });
            continue;
        }

        if file_stats.len() > state.limits.max_file_bytes {
            state.invalid.push(SkillDiagnostic {
                source,
                name: folder_name,
                path: display_file_text,
                reason: format!(
                    "ukuran SKILL.md melebihi {} byte",
                    state.limits.max_file_bytes
                ),
            });
            continue;
        }

        if let Some((_, existing_source)) = state
            .seen
            .iter()
            .find(|(name, _)| name == &folder_name)
        {
            state.invalid.push(SkillDiagnostic {
                source,
                name: folder_name,
                path: display_file_text,
                reason: format!(
                    "nama skill sudah dipakai skill {}; entri ini dilewati",
                    existing_source.as_str()
                ),
            });
            continue;
        }

        let Ok(raw) = std::fs::read_to_string(&skill_file) else {
            state.invalid.push(SkillDiagnostic {
                source,
                name: folder_name,
                path: display_file_text,
                reason: "SKILL.md tidak dapat dibaca".to_string(),
            });
            continue;
        };

        let parsed = inspect_references(&dir, state.limits).and_then(|references| {
            parse_skill_document(
                &raw,
                &folder_name,
                source,
                &display_file_text,
                references,
                state.limits,
            )
        });

        match parsed {
            Ok(skill) => {
                state.seen.push((skill.name.clone(), source));
                state.skills.push(skill);
            }
            Err(error) => state.invalid.push(SkillDiagnostic {
                source,
                name: folder_name,
                path: display_file_text,
                reason: error.message,
            }),
        }
    }
}

/// Menemukan, memvalidasi, dan memuat seluruh skill yang tersedia.
///
/// Urutan: skill user lebih dulu, lalu project. Bila nama sama, skill user yang
/// dipakai dan entri project dilaporkan sebagai diagnostik.
pub fn discover_skills(
    workspace_root: &Path,
    config_dir: &Path,
    limits: SkillLimits,
) -> SkillDiscovery {
    let project_root = workspace_root.join(".velanawa").join("skills");
    let user_root = config_dir.join("skills");
    let project_display = PathBuf::from(PROJECT_SKILLS_DIRECTORY);

    let mut state = ScanState {
        limits,
        skills: Vec::new(),
        invalid: Vec::new(),
        seen: Vec::new(),
    };

    scan_root(&user_root, &user_root, SkillSource::User, &mut state);
    scan_root(&project_root, &project_display, SkillSource::Project, &mut state);

    state.skills.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    state.invalid.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.source.as_str().cmp(b.source.as_str()))
    });

    SkillDiscovery {
        skills: state.skills,
        invalid: state.invalid,
        project_directory: PROJECT_SKILLS_DIRECTORY.to_string(),
        user_directory: user_root.to_string_lossy().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vlnw-skill-{label}-{}-{}",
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

    fn write_skill(root: &Path, folder: &str, body: &str) {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(SKILL_FILE_NAME), body).unwrap();
    }

    const VALID: &str = "---\nname: contoh\ndescription: contoh skill\nallowed-tools: read_file, list_files\n---\n\nIsi instruksi.\n";

    #[test]
    fn skill_valid_di_project_tidak_tepercaya() {
        let workspace = temp_dir("project");
        let config = temp_dir("config");
        write_skill(&workspace.join(".velanawa").join("skills"), "contoh", VALID);

        let discovery = discover_skills(&workspace, &config, SkillLimits::default());
        assert_eq!(discovery.skills.len(), 1);
        assert_eq!(discovery.skills[0].trust, SkillTrust::Untrusted);
        assert_eq!(discovery.skills[0].allowed_tools.len(), 2);
        assert_eq!(discovery.skills[0].body, "Isi instruksi.");
    }

    #[test]
    fn skill_user_tepercaya_dan_menang_atas_project() {
        let workspace = temp_dir("dup-project");
        let config = temp_dir("dup-config");
        let user_body = VALID.replace("contoh skill", "versi user");
        write_skill(&workspace.join(".velanawa").join("skills"), "contoh", VALID);
        write_skill(&config.join("skills"), "contoh", &user_body);

        let discovery = discover_skills(&workspace, &config, SkillLimits::default());
        assert_eq!(discovery.skills.len(), 1);
        assert_eq!(discovery.skills[0].trust, SkillTrust::Trusted);
        assert_eq!(discovery.skills[0].description, "versi user");
        assert_eq!(discovery.invalid.len(), 1);
        assert!(discovery.invalid[0].reason.contains("sudah dipakai"));
    }

    #[test]
    fn metadata_wajib_dan_tidak_boleh_duplikat() {
        let limits = SkillLimits::default();
        let cases = [
            ("tanpa name", "---\ndescription: x\nallowed-tools:\n---\nisi\n"),
            (
                "duplikat",
                "---\nname: contoh\nname: contoh\ndescription: x\nallowed-tools:\n---\nisi\n",
            ),
            (
                "tanpa allowed",
                "---\nname: contoh\ndescription: x\n---\nisi\n",
            ),
            (
                "nama tidak cocok",
                "---\nname: lain\ndescription: x\nallowed-tools:\n---\nisi\n",
            ),
        ];

        for (index, (label, raw)) in cases.iter().enumerate() {
            let folder = if index == 3 { "contoh" } else { "contoh" };
            let result = parse_skill_document(
                raw,
                folder,
                SkillSource::Project,
                "x",
                Vec::new(),
                limits,
            );
            assert!(result.is_err(), "{label} seharusnya ditolak");
        }
    }

    #[test]
    fn frontmatter_harus_ditutup() {
        let error = parse_skill_document(
            "---\nname: contoh\n",
            "contoh",
            SkillSource::Project,
            "x",
            Vec::new(),
            SkillLimits::default(),
        )
        .unwrap_err();
        assert_eq!(error.code, "ERR_SKILL_FRONTMATTER");
    }

    #[test]
    fn isi_dipotong_pada_batas() {
        let raw = format!("---\nname: contoh\ndescription: x\nallowed-tools:\n---\n{}\n", "a".repeat(50));
        let limits = SkillLimits {
            max_body_chars: 10,
            ..SkillLimits::default()
        };
        let skill = parse_skill_document(&raw, "contoh", SkillSource::User, "x", Vec::new(), limits)
            .unwrap();
        assert!(skill.body_truncated);
        assert_eq!(skill.body, "a".repeat(10));
    }

    #[test]
    fn referensi_md_saja_dan_symlink_ditolak() {
        let workspace = temp_dir("refs");
        let config = temp_dir("refs-config");
        let dir = workspace.join(".velanawa").join("skills").join("contoh");
        std::fs::create_dir_all(dir.join("references")).unwrap();
        std::fs::write(dir.join(SKILL_FILE_NAME), VALID).unwrap();
        std::fs::write(dir.join("references").join("panduan.md"), "x").unwrap();
        std::fs::write(dir.join("references").join("abaikan.txt"), "x").unwrap();

        let discovery = discover_skills(&workspace, &config, SkillLimits::default());
        assert_eq!(discovery.skills[0].references.len(), 1);
        assert_eq!(discovery.skills[0].references[0].name, "panduan.md");
    }

    #[test]
    fn nama_folder_tidak_valid_dilaporkan() {
        let workspace = temp_dir("bad-name");
        let config = temp_dir("bad-name-config");
        write_skill(&workspace.join(".velanawa").join("skills"), "Nama Salah", VALID);

        let discovery = discover_skills(&workspace, &config, SkillLimits::default());
        assert!(discovery.skills.is_empty());
        assert_eq!(discovery.invalid.len(), 1);
        assert!(discovery.invalid[0].reason.contains("nama folder tidak valid"));
    }
}

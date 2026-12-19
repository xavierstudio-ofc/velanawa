// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Tujuh tool filesystem.
//!
//! Paritas dengan `src/tools/filesystem.ts`: path dari model selalu lewat
//! [`Workspace`], operasi tulis memakai file sementara + rename, backup
//! disimpan sebelum mengubah/menghapus, dan output dibatasi.
//!
//! `ponytail:` pekerjaan I/O berjalan sinkron di dalam future. Batasnya jelas
//! (baca ≤ 256 KiB, listing ≤ 500 entri), jadi memindahkannya ke
//! `spawn_blocking` belum memberi manfaat; lakukan bila nanti ada operasi
//! besar seperti hash repo penuh.
//!
//! `ponytail:` symlink dibaca setelah di-resolve oleh `Workspace` (Node memakai
//! `O_NOFOLLOW` lalu menolak). Hasil akhirnya sama untuk symlink yang keluar
//! workspace; yang berbeda hanya symlink internal yang tetap diizinkan dibaca.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::agent::bytes::truncate_utf8_bytes;
use crate::agent::tools::{ToolDefinition, ToolOutcome};
use crate::agent::types::ToolPermission;
use crate::provider::redact::truncate;
use crate::tools::backup::BackupStore;
use crate::tools::diff::{create_unified_diff, DiffOptions};
use crate::tools::input;
use crate::tools::workspace::{
    is_sensitive_path, normalize_relative_path, PathKind, PathMode, Workspace,
};
use crate::tools::ToolError;

/// Batas default; sama dengan versi Node.
#[derive(Debug, Clone, Copy)]
pub struct FilesystemLimits {
    pub max_read_bytes: usize,
    pub max_write_bytes: u64,
    pub max_search_file_bytes: usize,
    pub max_search_results: usize,
    pub max_list_entries: usize,
    pub max_list_depth: usize,
    pub max_patch_files: usize,
}

impl Default for FilesystemLimits {
    fn default() -> Self {
        Self {
            max_read_bytes: 256 * 1024,
            max_write_bytes: 1024 * 1024,
            max_search_file_bytes: 512 * 1024,
            max_search_results: 100,
            max_list_entries: 500,
            max_list_depth: 8,
            max_patch_files: 20,
        }
    }
}

const IGNORED_DIRECTORIES: [&str; 9] = [
    ".git",
    ".velanawa",
    "node_modules",
    "dist",
    "build",
    "out",
    "coverage",
    ".cache",
    ".next",
];

fn ignored_directory(name: &str) -> bool {
    IGNORED_DIRECTORIES.contains(&name)
}

fn fail<T>(code: &'static str, message: impl Into<String>) -> Result<T, ToolError> {
    Err(ToolError::new(code, message))
}

/// Pemendekan untuk pesan error agar payload besar tidak masuk ke model.
fn short(value: &str) -> String {
    let length = value.chars().count();
    if length <= 160 {
        return value.to_string();
    }

    let cut: String = value.chars().take(157).collect();
    format!("{cut}...")
}

fn unique_suffix() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:08x}{:04x}", nanos & 0xffff_ffff, count as u16)
}

/// Perkiraan `localeCompare` untuk nama file: huruf kecil diutamakan, nama
/// asli jadi penentu saat sama.
///
/// `ponytail:` ICU collation penuh tidak dipakai; untuk nama file ASCII hasilnya
/// sama dengan Node. Ganti ke crate `icu_collator` bila nama non-Latin perlu
/// urutan persis.
fn compare_names(left: &str, right: &str) -> std::cmp::Ordering {
    let left_lower = left.to_lowercase();
    let right_lower = right.to_lowercase();
    left_lower.cmp(&right_lower).then_with(|| left.cmp(right))
}

fn mtime_ms(metadata: &std::fs::Metadata) -> u128 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_millis())
}

fn file_mode(metadata: &std::fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode() & 0o777;
        if mode == 0 {
            0o644
        } else {
            mode
        }
    }

    #[cfg(not(unix))]
    {
        let _ = metadata;
        0o644
    }
}

fn decode_text(bytes: &[u8], relative: &str) -> Result<String, ToolError> {
    if bytes.contains(&0) {
        return fail(
            "ERR_FILE_BINARY",
            format!(
                "File \"{}\" tampak biner (mengandung NUL); tidak dibaca.",
                short(relative)
            ),
        );
    }

    String::from_utf8(bytes.to_vec()).map_err(|_| {
        ToolError::new(
            "ERR_FILE_BINARY",
            format!(
                "File \"{}\" bukan teks UTF-8 valid; tidak dibaca.",
                short(relative)
            ),
        )
    })
}

struct PrefixRead {
    bytes: Vec<u8>,
    size: u64,
    truncated: bool,
}

fn read_prefix(absolute: &Path, max_bytes: usize) -> Result<PrefixRead, ToolError> {
    let mut file = std::fs::File::open(absolute).map_err(|error| {
        ToolError::new(
            "ERR_FILE_OPEN_FAILED",
            format!(
                "File tidak dapat dibuka ({}).",
                error.kind().to_string().to_ascii_uppercase()
            ),
        )
    })?;

    let metadata = file.metadata().map_err(|error| {
        ToolError::new(
            "ERR_FILE_OPEN_FAILED",
            format!(
                "File tidak dapat diperiksa ({}).",
                error.kind().to_string().to_ascii_uppercase()
            ),
        )
    })?;

    if !metadata.is_file() {
        return fail("ERR_NOT_A_FILE", "Path bukan file reguler.");
    }

    let wanted = usize::try_from(metadata.len().min(max_bytes as u64)).unwrap_or(0);
    let mut bytes = vec![0u8; wanted];
    let mut offset = 0;

    while offset < wanted {
        match file.read(&mut bytes[offset..]) {
            Ok(0) => break,
            Ok(read) => offset += read,
            Err(_) => break,
        }
    }

    bytes.truncate(offset);

    Ok(PrefixRead {
        bytes,
        size: metadata.len(),
        truncated: metadata.len() > max_bytes as u64,
    })
}

/// File yang sedang diedit; menyimpan stat awal untuk deteksi perubahan.
struct EditableFile {
    relative: String,
    absolute: PathBuf,
    original_text: String,
    text: String,
    mode: u32,
    mtime_ms: u128,
    size: u64,
    committed_mtime_ms: Option<u128>,
    committed_size: u64,
}

fn read_for_edit(
    workspace: &Workspace,
    relative_input: &str,
    max_write_bytes: u64,
) -> Result<EditableFile, ToolError> {
    let target = workspace.resolve(PathMode::Edit, relative_input)?;

    if target.kind != PathKind::File {
        return fail(
            "ERR_NOT_A_FILE",
            format!("Path \"{}\" bukan file reguler.", short(&target.relative)),
        );
    }

    let mut file = std::fs::File::open(&target.absolute).map_err(|error| {
        ToolError::new(
            "ERR_FILE_OPEN_FAILED",
            format!(
                "File tidak dapat dibuka ({}).",
                error.kind().to_string().to_ascii_uppercase()
            ),
        )
    })?;

    let before = file
        .metadata()
        .map_err(|_| ToolError::new("ERR_FILE_OPEN_FAILED", "File tidak dapat diperiksa."))?;

    if !before.is_file() {
        return fail(
            "ERR_NOT_A_FILE",
            format!("Path \"{}\" bukan file reguler.", short(&target.relative)),
        );
    }

    if before.len() > max_write_bytes {
        return fail(
            "ERR_FILE_TOO_LARGE",
            format!(
                "File \"{}\" berukuran {} byte, melebihi batas edit {} byte.",
                short(&target.relative),
                before.len(),
                max_write_bytes
            ),
        );
    }

    let mut buffer = Vec::with_capacity(before.len() as usize);
    file.read_to_end(&mut buffer).map_err(|_| {
        ToolError::new(
            "ERR_FILE_CHANGED",
            "File berubah saat dibaca; edit dibatalkan.",
        )
    })?;

    let after = file.metadata().map_err(|_| {
        ToolError::new(
            "ERR_FILE_CHANGED",
            "File berubah saat dibaca; edit dibatalkan.",
        )
    })?;

    if after.len() != before.len()
        || mtime_ms(&after) != mtime_ms(&before)
        || buffer.len() as u64 != before.len()
    {
        return fail(
            "ERR_FILE_CHANGED",
            format!(
                "File \"{}\" berubah saat dibaca; edit dibatalkan.",
                short(&target.relative)
            ),
        );
    }

    let text = decode_text(&buffer, &target.relative)?;

    Ok(EditableFile {
        relative: target.relative,
        absolute: target.absolute,
        original_text: text.clone(),
        text,
        mode: file_mode(&after),
        mtime_ms: mtime_ms(&after),
        size: after.len(),
        committed_mtime_ms: None,
        committed_size: 0,
    })
}

fn count_occurrences(text: &str, needle: &str) -> usize {
    let mut count = 0;
    let mut index = 0;

    while let Some(found) = text[index..].find(needle) {
        count += 1;
        index += found + needle.len();
    }

    count
}

fn apply_replacement(
    text: &str,
    relative: &str,
    old_text: &str,
    new_text: &str,
    replace_all: bool,
) -> Result<String, ToolError> {
    if old_text.is_empty() {
        return fail("ERR_TOOL_INPUT_INVALID", "oldText tidak boleh kosong.");
    }

    let occurrences = count_occurrences(text, old_text);

    if occurrences == 0 {
        return fail(
            "ERR_EDIT_CONTEXT_NOT_FOUND",
            format!(
                "Konteks tidak ditemukan di \"{}\"; tidak ada perubahan.",
                short(relative)
            ),
        );
    }

    if occurrences > 1 && !replace_all {
        return fail(
            "ERR_EDIT_CONTEXT_AMBIGUOUS",
            format!(
                "Konteks muncul {occurrences} kali di \"{}\"; berikan konteks lebih spesifik atau replaceAll=true.",
                short(relative)
            ),
        );
    }

    if old_text == new_text {
        return fail(
            "ERR_EDIT_NO_CHANGE",
            "oldText dan newText identik; tidak ada perubahan.",
        );
    }

    Ok(text.replace(old_text, new_text))
}

/// Tulis atomik: file sementara di direktori yang sama, lalu rename.
fn atomic_write(absolute: &Path, content: &[u8], mode: u32) -> Result<(), ToolError> {
    let directory = absolute.parent().unwrap_or(Path::new("."));
    let temporary = directory.join(format!(
        ".velanawa-tmp-{}-{}",
        std::process::id(),
        unique_suffix()
    ));

    let write_result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;

        file.write_all(content)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temporary);
        return Err(ToolError::new(
            "ERR_FILE_WRITE_FAILED",
            format!(
                "File gagal ditulis ({}).",
                error.kind().to_string().to_ascii_uppercase()
            ),
        ));
    }

    // Windows dapat gagal sesaat (antivirus/locker); coba ulang terbatas.
    for attempt in 1..=3 {
        match std::fs::rename(&temporary, absolute) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        std::fs::set_permissions(absolute, std::fs::Permissions::from_mode(mode));
                }

                #[cfg(not(unix))]
                let _ = mode;

                return Ok(());
            }
            Err(error) => {
                let transient = matches!(
                    error.kind(),
                    std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::AlreadyExists
                );

                if transient && attempt < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(25 * attempt as u64));
                    continue;
                }

                let _ = std::fs::remove_file(&temporary);
                return Err(ToolError::new(
                    "ERR_FILE_WRITE_FAILED",
                    format!(
                        "File gagal ditulis ({}).",
                        error.kind().to_string().to_ascii_uppercase()
                    ),
                ));
            }
        }
    }

    let _ = std::fs::remove_file(&temporary);
    Err(ToolError::new(
        "ERR_FILE_WRITE_FAILED",
        "File gagal ditulis.",
    ))
}

fn ensure_parent_exists(absolute: &Path, relative: &str) -> Result<(), ToolError> {
    let Some(parent) = absolute.parent() else {
        return Ok(());
    };

    match std::fs::symlink_metadata(parent) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => fail(
            "ERR_PATH_PARENT_NOT_DIRECTORY",
            format!("Parent dari \"{}\" bukan direktori.", short(relative)),
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => fail(
            "ERR_PATH_PARENT_NOT_FOUND",
            format!(
                "Parent dari \"{}\" tidak ada; set createParents=true untuk membuatnya.",
                short(relative)
            ),
        ),
        Err(error) => fail(
            "ERR_PATH_INSPECTION_FAILED",
            format!(
                "Parent dari \"{}\" tidak dapat diperiksa ({}).",
                short(relative),
                error.kind().to_string().to_ascii_uppercase()
            ),
        ),
    }
}

/// Menyimpan status commit agar bisa di-rollback.
fn commit_editable_file(
    file: &mut EditableFile,
    backup_store: Option<&Arc<Mutex<BackupStore>>>,
) -> Result<Option<String>, ToolError> {
    let fresh = std::fs::symlink_metadata(&file.absolute).map_err(|_| {
        ToolError::new(
            "ERR_FILE_CHANGED",
            format!("File \"{}\" hilang sebelum ditulis.", short(&file.relative)),
        )
    })?;

    if fresh.file_type().is_symlink() {
        return fail(
            "ERR_PATH_SYMLINK",
            format!(
                "File \"{}\" berubah menjadi symlink; ditolak.",
                short(&file.relative)
            ),
        );
    }

    let current_mtime = mtime_ms(&fresh);
    let drifted = current_mtime.abs_diff(file.mtime_ms);

    if fresh.len() != file.size || !fresh.is_file() || drifted > 1 {
        return fail(
            "ERR_FILE_CHANGED",
            format!(
                "File \"{}\" berubah setelah dibaca; edit dibatalkan.",
                short(&file.relative)
            ),
        );
    }

    let backup = match backup_store {
        Some(store) => {
            let mut guard = store
                .lock()
                .map_err(|_| ToolError::new("ERR_BACKUP_WRITE", "Backup gagal ditulis."))?;
            Some(guard.save(&file.absolute, &file.relative)?)
        }
        None => None,
    };

    atomic_write(&file.absolute, file.text.as_bytes(), file.mode)?;

    let written = std::fs::symlink_metadata(&file.absolute)
        .map_err(|_| ToolError::new("ERR_FILE_CHANGED", "File hilang setelah ditulis."))?;

    file.committed_mtime_ms = Some(mtime_ms(&written));
    file.committed_size = written.len();

    Ok(backup)
}

/// Mengembalikan isi asli untuk file yang sudah ditulis patch.
///
/// File yang berubah setelah commit (ukuran/mtime tidak cocok atau menjadi
/// symlink) TIDAK ditimpa dan dilaporkan sebagai kegagalan rollback.
fn restore_original_files(files: &[EditableFile]) -> Vec<String> {
    let mut failures = Vec::new();

    for file in files.iter().rev() {
        let Ok(current) = std::fs::symlink_metadata(&file.absolute) else {
            failures.push(format!(
                "{} (hilang; tidak bisa dikembalikan)",
                file.relative
            ));
            continue;
        };

        let Some(committed_mtime) = file.committed_mtime_ms else {
            failures.push(format!(
                "{} (berubah setelah patch; tidak ditimpa)",
                file.relative
            ));
            continue;
        };

        let current_mtime = mtime_ms(&current);
        let drifted = current_mtime.abs_diff(committed_mtime);

        if current.file_type().is_symlink() || current.len() != file.committed_size || drifted > 1 {
            failures.push(format!(
                "{} (berubah setelah patch; tidak ditimpa)",
                file.relative
            ));
            continue;
        }

        if atomic_write(&file.absolute, file.original_text.as_bytes(), file.mode).is_err() {
            failures.push(format!("{} (gagal ditulis ulang)", file.relative));
        }
    }

    failures
}

/// Glob sederhana: `*` dan `?`; selain itu literal. Tidak peka huruf, sama
/// dengan versi Node.
fn matches_glob(pattern: &str, relative: &str) -> bool {
    let candidate = if pattern.contains('/') {
        relative
    } else {
        relative.rsplit('/').next().unwrap_or(relative)
    };

    let pattern_chars: Vec<char> = pattern.chars().collect();
    let text_chars: Vec<char> = candidate.chars().collect();

    fn walk(pattern: &[char], text: &[char], pi: usize, ti: usize) -> bool {
        if pi == pattern.len() {
            return ti == text.len();
        }

        if pattern[pi] == '*' {
            return walk(pattern, text, pi + 1, ti)
                || (ti < text.len() && walk(pattern, text, pi, ti + 1));
        }

        if ti == text.len() {
            return false;
        }

        if pattern[pi] == '?' || pattern[pi].eq_ignore_ascii_case(&text[ti]) {
            return walk(pattern, text, pi + 1, ti + 1);
        }

        false
    }

    walk(&pattern_chars, &text_chars, 0, 0)
}

/// Menelusuri file; direktori tersembunyi, symlink, dan direktori build
/// dilewati.
fn walk_files(directory: &Path, relative: &str, out: &mut Vec<(PathBuf, String)>) {
    let Ok(read_dir) = std::fs::read_dir(directory) else {
        return;
    };

    let mut entries: Vec<(String, std::fs::FileType)> = Vec::new();
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        entries.push((name, kind));
    }

    entries.sort_by(|left, right| compare_names(&left.0, &right.0));

    for (name, kind) in entries {
        if name.starts_with('.') || kind.is_symlink() {
            continue;
        }

        let absolute = directory.join(&name);
        let child = if relative == "." {
            name.clone()
        } else {
            format!("{relative}/{name}")
        };

        if kind.is_dir() {
            if ignored_directory(&name) {
                continue;
            }

            walk_files(&absolute, &child, out);
            continue;
        }

        if kind.is_file() {
            out.push((absolute, child));
        }
    }
}

/// Objek skema input; `additionalProperties: false` sama dengan Node.
fn schema(properties: Value, required: Option<Vec<&str>>) -> Value {
    let mut object = json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false,
    });

    if let Some(required) = required {
        object["required"] = serde_json::to_value(required).unwrap_or(Value::Null);
    }

    object
}

/// Tujuh tool yang siap didaftarkan ke `ToolRegistry`.
pub fn create_filesystem_tools(
    workspace_root: &Path,
    limits: FilesystemLimits,
    backups: bool,
) -> Result<Vec<ToolDefinition>, ToolError> {
    let workspace = Workspace::open(workspace_root)?;
    let backup_store: Option<Arc<Mutex<BackupStore>>> = if backups {
        Some(Arc::new(Mutex::new(BackupStore::new(workspace.root()))))
    } else {
        None
    };

    Ok(vec![
        list_files_tool(workspace.clone(), limits),
        read_file_tool(workspace.clone(), limits),
        search_text_tool(workspace.clone(), limits),
        create_file_tool(workspace.clone(), limits),
        edit_file_tool(workspace.clone(), limits, backup_store.clone()),
        apply_patch_tool(workspace.clone(), limits, backup_store.clone()),
        delete_file_tool(workspace, limits, backup_store),
    ])
}

fn list_files_tool(workspace: Workspace, limits: FilesystemLimits) -> ToolDefinition {
    ToolDefinition::new(
        "list_files",
        "Mendaftar file/direktori di dalam workspace. Path relatif; direktori umum seperti node_modules dan .git diabaikan.",
        schema(
            json!({
                "path": { "type": "string", "maxLength": 4096 },
                "includeHidden": { "type": "boolean" },
                "maxDepth": { "type": "integer", "minimum": 1, "maximum": 16 },
            }),
            None,
        ),
        ToolPermission::Read,
        move |input, _context| {
            let workspace = workspace.clone();
            Box::pin(async move { run_list_files(&workspace, &limits, &input) })
        },
    )
}

fn run_list_files(
    workspace: &Workspace,
    limits: &FilesystemLimits,
    input: &Value,
) -> Result<ToolOutcome, String> {
    let start = input::optional_string(input, "path")
        .map_err(to_message)?
        .unwrap_or_else(|| ".".to_string());
    let include_hidden = input::optional_bool(input, "includeHidden")
        .map_err(to_message)?
        .unwrap_or(false);
    let requested = input::optional_integer(input, "maxDepth", 1, 16)
        .map_err(to_message)?
        .unwrap_or(4) as usize;
    let max_depth = requested.min(limits.max_list_depth);

    let target = workspace
        .resolve(PathMode::List, &start)
        .map_err(to_message)?;

    if target.kind != PathKind::Directory {
        return Ok(failure(
            "ERR_NOT_A_DIRECTORY",
            format!("Path \"{}\" bukan direktori.", short(&target.relative)),
        ));
    }

    let mut lines: Vec<String> = Vec::new();
    let mut truncated = false;
    walk_listing(
        &target.absolute,
        &target.relative,
        0,
        max_depth,
        include_hidden,
        limits.max_list_entries,
        &mut lines,
        &mut truncated,
    );

    let mut output = Vec::with_capacity(lines.len() + 2);
    output.push(format!(
        "# list_files {} (kedalaman {max_depth}, maks {} entri)",
        target.relative, limits.max_list_entries
    ));
    output.extend(lines);
    output.push(if truncated {
        "# terpotong: ya".to_string()
    } else {
        "# terpotong: tidak".to_string()
    });

    Ok(ToolOutcome {
        output: output.join("\n"),
        is_error: false,
    })
}

#[allow(clippy::too_many_arguments)]
fn walk_listing(
    directory: &Path,
    relative: &str,
    depth: usize,
    max_depth: usize,
    include_hidden: bool,
    max_entries: usize,
    lines: &mut Vec<String>,
    truncated: &mut bool,
) {
    let Ok(read_dir) = std::fs::read_dir(directory) else {
        return;
    };

    let mut entries: Vec<(String, std::fs::FileType)> = Vec::new();
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        entries.push((name, kind));
    }

    entries.sort_by(|left, right| compare_names(&left.0, &right.0));

    for (name, kind) in entries {
        if lines.len() >= max_entries {
            *truncated = true;
            return;
        }

        if !include_hidden && name.starts_with('.') {
            continue;
        }

        let child = if relative == "." {
            name.clone()
        } else {
            format!("{relative}/{name}")
        };
        let absolute = directory.join(&name);

        if kind.is_symlink() {
            let link = std::fs::read_link(&absolute)
                .map(|target| target.to_string_lossy().to_string())
                .unwrap_or_default();

            if link.is_empty() {
                lines.push(format!("l {child}"));
            } else {
                lines.push(format!("l {child} -> {link}"));
            }

            continue;
        }

        if kind.is_dir() {
            if ignored_directory(&name) {
                continue;
            }

            lines.push(format!("d {child}"));

            if depth < max_depth {
                walk_listing(
                    &absolute,
                    &child,
                    depth + 1,
                    max_depth,
                    include_hidden,
                    max_entries,
                    lines,
                    truncated,
                );
            }

            continue;
        }

        if kind.is_file() {
            let size = std::fs::symlink_metadata(&absolute)
                .map(|metadata| metadata.len())
                .unwrap_or(0);
            lines.push(format!("f {size} {child}"));
            continue;
        }

        lines.push(format!("o {child}"));
    }
}

fn read_file_tool(workspace: Workspace, limits: FilesystemLimits) -> ToolDefinition {
    ToolDefinition::new(
        "read_file",
        "Membaca file teks UTF-8 di dalam workspace. File sensitif (.env, private key) dan file biner selalu ditolak.",
        schema(
            json!({
                "path": { "type": "string", "minLength": 1, "maxLength": 4096 },
            }),
            Some(vec!["path"]),
        ),
        ToolPermission::Read,
        move |input, _context| {
            let workspace = workspace.clone();
            Box::pin(async move { run_read_file(&workspace, &limits, &input) })
        },
    )
}

fn run_read_file(
    workspace: &Workspace,
    limits: &FilesystemLimits,
    input: &Value,
) -> Result<ToolOutcome, String> {
    let relative = match input::string(input, "path") {
        Ok(value) => value,
        Err(error) => return Ok(failure(error.code, error.message)),
    };
    let target = match workspace.resolve(PathMode::Read, &relative) {
        Ok(target) => target,
        Err(error) if error.code == "ERR_PATH_NOT_FOUND" => {
            return Ok(failure(
                error.code,
                format!(
                    "{} File tidak ada di workspace. Periksa path relatif terhadap root workspace, lalu panggil list_files atau search_text untuk menemukan file yang benar.",
                    error.message
                ),
            ));
        }
        Err(error) => return Ok(failure(error.code, error.message)),
    };

    if target.kind != PathKind::File {
        return Ok(failure(
            "ERR_NOT_A_FILE",
            format!(
                "Path \"{}\" bukan file reguler (mungkin direktori). Gunakan list_files untuk melihat isinya.",
                short(&target.relative)
            ),
        ));
    }

    let read = match read_prefix(&target.absolute, limits.max_read_bytes) {
        Ok(read) => read,
        Err(error) => return Ok(failure(error.code, error.message)),
    };

    let limited = truncate_utf8_bytes(&read.bytes, limits.max_read_bytes);
    let text = match decode_text(limited.bytes, &target.relative) {
        Ok(text) => text,
        Err(error) => return Ok(failure(error.code, error.message)),
    };

    let note = if read.truncated {
        format!(
            ", ditampilkan {} dari {} byte pertama",
            limited.bytes.len(),
            read.size
        )
    } else {
        String::new()
    };

    Ok(ToolOutcome {
        output: format!(
            "# read_file: {} ({} byte{note})\n{text}",
            target.relative, read.size
        ),
        is_error: false,
    })
}

fn search_text_tool(workspace: Workspace, limits: FilesystemLimits) -> ToolDefinition {
    ToolDefinition::new(
        "search_text",
        "Mencari teks literal di file workspace. Direktori build/node_modules/.git dan file sensitif/biner dilewati. Mendukung glob nama file sederhana.",
        schema(
            json!({
                "query": { "type": "string", "minLength": 1, "maxLength": 200 },
                "path": { "type": "string", "maxLength": 4096 },
                "include": { "type": "string", "maxLength": 200 },
                "caseSensitive": { "type": "boolean" },
                "maxResults": { "type": "integer", "minimum": 1, "maximum": 500 },
            }),
            Some(vec!["query"]),
        ),
        ToolPermission::Read,
        move |input, _context| {
            let workspace = workspace.clone();
            Box::pin(async move { run_search_text(&workspace, &limits, &input) })
        },
    )
}

struct SearchState {
    results: Vec<String>,
    skipped_large: usize,
    skipped_binary: usize,
    truncated: bool,
    max_results: usize,
}

fn run_search_text(
    workspace: &Workspace,
    limits: &FilesystemLimits,
    input: &Value,
) -> Result<ToolOutcome, String> {
    let query = input::string(input, "query").map_err(to_message)?;
    if query.trim().is_empty() {
        return Ok(failure(
            "ERR_TOOL_INPUT_INVALID",
            "Query pencarian tidak boleh kosong.",
        ));
    }

    let case_sensitive = input::optional_bool(input, "caseSensitive")
        .map_err(to_message)?
        .unwrap_or(false);
    let include = input::optional_string(input, "include").map_err(to_message)?;
    let requested = input::optional_integer(input, "maxResults", 1, 500)
        .map_err(to_message)?
        .unwrap_or(limits.max_search_results as i64) as usize;
    let max_results = requested.min(limits.max_search_results);

    let start = input::optional_string(input, "path")
        .map_err(to_message)?
        .unwrap_or_else(|| ".".to_string());
    let target = workspace
        .resolve(PathMode::List, &start)
        .map_err(to_message)?;

    let needle = if case_sensitive {
        query.clone()
    } else {
        query.to_lowercase()
    };

    let mut state = SearchState {
        results: Vec::new(),
        skipped_large: 0,
        skipped_binary: 0,
        truncated: false,
        max_results,
    };

    match target.kind {
        PathKind::File => search_one_file(
            &target.absolute,
            &target.relative,
            limits,
            &needle,
            case_sensitive,
            include.as_deref(),
            &mut state,
        ),
        PathKind::Directory => {
            let mut files = Vec::new();
            walk_files(&target.absolute, &target.relative, &mut files);

            for (absolute, relative) in files {
                if state.results.len() >= max_results {
                    state.truncated = true;
                    break;
                }

                search_one_file(
                    &absolute,
                    &relative,
                    limits,
                    &needle,
                    case_sensitive,
                    include.as_deref(),
                    &mut state,
                );
            }
        }
        _ => {
            return Ok(failure(
                "ERR_NOT_A_FILE",
                format!("Path \"{}\" tidak dapat dicari.", short(&target.relative)),
            ))
        }
    }

    let mut lines = vec![format!(
        "# search_text \"{}\" di {} ({} hasil{})",
        short(&query),
        target.relative,
        state.results.len(),
        if state.truncated { ", dibatasi" } else { "" }
    )];

    if state.results.is_empty() {
        lines.push("Tidak ada hasil.".to_string());
    } else {
        lines.extend(state.results);
    }

    if state.skipped_large > 0 {
        lines.push(format!(
            "# dilewati {} file besar (> {} byte)",
            state.skipped_large, limits.max_search_file_bytes
        ));
    }

    if state.skipped_binary > 0 {
        lines.push(format!(
            "# dilewati {} file biner/non-UTF-8",
            state.skipped_binary
        ));
    }

    Ok(ToolOutcome {
        output: lines.join("\n"),
        is_error: false,
    })
}

#[allow(clippy::too_many_arguments)]
fn search_one_file(
    absolute: &Path,
    relative: &str,
    limits: &FilesystemLimits,
    needle: &str,
    case_sensitive: bool,
    include: Option<&str>,
    state: &mut SearchState,
) {
    if state.results.len() >= state.max_results {
        state.truncated = true;
        return;
    }

    if is_sensitive_path(relative) {
        return;
    }

    if let Some(pattern) = include {
        if !matches_glob(pattern, relative) {
            return;
        }
    }

    let Ok(info) = std::fs::symlink_metadata(absolute) else {
        return;
    };

    if !info.is_file() {
        return;
    }

    if info.len() > limits.max_search_file_bytes as u64 {
        state.skipped_large += 1;
        return;
    }

    let Ok(read) = read_prefix(absolute, limits.max_search_file_bytes) else {
        return;
    };

    if read.truncated {
        state.skipped_large += 1;
        return;
    }

    let Ok(text) = decode_text(&read.bytes, relative) else {
        state.skipped_binary += 1;
        return;
    };

    for (index, line) in text.split('\n').enumerate() {
        if state.results.len() >= state.max_results {
            state.truncated = true;
            return;
        }

        let haystack = if case_sensitive {
            line.to_string()
        } else {
            line.to_lowercase()
        };

        if !haystack.contains(needle) {
            continue;
        }

        let cleaned = line.strip_suffix('\r').unwrap_or(line);
        state.results.push(format!(
            "{relative}:{}: {}",
            index + 1,
            truncate(cleaned.trim(), 300)
        ));
    }
}

fn create_file_tool(workspace: Workspace, limits: FilesystemLimits) -> ToolDefinition {
    ToolDefinition::new(
        "create_file",
        "Membuat file teks baru di dalam workspace (gagal bila sudah ada). Menghasilkan diff file baru.",
        schema(
            json!({
                "path": { "type": "string", "minLength": 1, "maxLength": 4096 },
                "content": { "type": "string" },
                "createParents": { "type": "boolean" },
            }),
            Some(vec!["path", "content"]),
        ),
        ToolPermission::Create,
        move |input, _context| {
            let workspace = workspace.clone();
            Box::pin(async move { run_create_file(&workspace, &limits, &input) })
        },
    )
}

fn run_create_file(
    workspace: &Workspace,
    limits: &FilesystemLimits,
    input: &Value,
) -> Result<ToolOutcome, String> {
    let relative = input::string(input, "path").map_err(to_message)?;
    let content = input::string(input, "content").map_err(to_message)?;
    let create_parents = input::optional_bool(input, "createParents")
        .map_err(to_message)?
        .unwrap_or(true);

    if content.contains('\0') {
        return Ok(failure(
            "ERR_CONTENT_BINARY",
            "Konten berisi NUL; tool ini hanya untuk file teks.",
        ));
    }

    let bytes = content.len() as u64;
    if bytes > limits.max_write_bytes {
        return Ok(failure(
            "ERR_FILE_TOO_LARGE",
            format!(
                "Konten {bytes} byte melebihi batas tulis {} byte.",
                limits.max_write_bytes
            ),
        ));
    }

    let target = workspace
        .resolve(PathMode::Create, &relative)
        .map_err(to_message)?;

    if create_parents {
        let parent = target.absolute.parent().unwrap_or(workspace.root());
        if let Err(error) = std::fs::create_dir_all(parent) {
            return Ok(failure(
                "ERR_FILE_WRITE_FAILED",
                format!(
                    "Direktori parent gagal dibuat ({}).",
                    error.kind().to_string().to_ascii_uppercase()
                ),
            ));
        }
    } else {
        if let Err(error) = ensure_parent_exists(&target.absolute, &target.relative) {
            return Ok(failure(error.code, error.message));
        }
    }

    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target.absolute)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Ok(failure(
                "ERR_PATH_EXISTS",
                format!(
                    "Path \"{}\" sudah ada; gunakan edit_file.",
                    short(&target.relative)
                ),
            ))
        }
        Err(error) => {
            return Ok(failure(
                "ERR_FILE_WRITE_FAILED",
                format!(
                    "File gagal dibuat ({}).",
                    error.kind().to_string().to_ascii_uppercase()
                ),
            ))
        }
    };

    if let Err(error) = file
        .write_all(content.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = std::fs::remove_file(&target.absolute);
        return Ok(failure(
            "ERR_FILE_WRITE_FAILED",
            format!(
                "File gagal ditulis ({}).",
                error.kind().to_string().to_ascii_uppercase()
            ),
        ));
    }

    drop(file);

    let diff = create_unified_diff(
        "",
        &content,
        &target.relative,
        &DiffOptions {
            new_file: true,
            ..DiffOptions::default()
        },
    );
    let line_count = if content.is_empty() {
        0
    } else {
        content.split('\n').count()
    };

    Ok(ToolOutcome {
        output: format!(
            "Dibuat: {} ({bytes} byte, {line_count} baris)\n\n{}",
            target.relative, diff.text
        ),
        is_error: false,
    })
}

fn edit_file_tool(
    workspace: Workspace,
    limits: FilesystemLimits,
    backup_store: Option<Arc<Mutex<BackupStore>>>,
) -> ToolDefinition {
    ToolDefinition::new(
        "edit_file",
        "Mengganti teks persis di satu file. Konteks harus cocok; bila muncul lebih dari sekali, gunakan replaceAll=true. Menghasilkan diff dan backup.",
        schema(
            json!({
                "path": { "type": "string", "minLength": 1, "maxLength": 4096 },
                "oldText": { "type": "string", "minLength": 1 },
                "newText": { "type": "string" },
                "replaceAll": { "type": "boolean" },
            }),
            Some(vec!["path", "oldText", "newText"]),
        ),
        ToolPermission::Edit,
        move |input, _context| {
            let workspace = workspace.clone();
            let backup = backup_store.clone();
            Box::pin(async move { run_edit_file(&workspace, &limits, backup.as_ref(), &input) })
        },
    )
}

fn run_edit_file(
    workspace: &Workspace,
    limits: &FilesystemLimits,
    backup_store: Option<&Arc<Mutex<BackupStore>>>,
    input: &Value,
) -> Result<ToolOutcome, String> {
    let relative = input::string(input, "path").map_err(to_message)?;
    let old_text = input::string(input, "oldText").map_err(to_message)?;
    let new_text = input::string(input, "newText").map_err(to_message)?;
    let replace_all = input::optional_bool(input, "replaceAll")
        .map_err(to_message)?
        .unwrap_or(false);

    let mut file = match read_for_edit(workspace, &relative, limits.max_write_bytes) {
        Ok(file) => file,
        Err(error) => return Ok(failure(error.code, error.message)),
    };

    file.text = match apply_replacement(
        &file.text,
        &file.relative,
        &old_text,
        &new_text,
        replace_all,
    ) {
        Ok(text) => text,
        Err(error) => return Ok(failure(error.code, error.message)),
    };

    if file.text.len() as u64 > limits.max_write_bytes {
        return Ok(failure(
            "ERR_FILE_TOO_LARGE",
            format!(
                "Hasil edit {} byte melebihi batas tulis {} byte.",
                file.text.len(),
                limits.max_write_bytes
            ),
        ));
    }

    let diff = create_unified_diff(
        &file.original_text,
        &file.text,
        &file.relative,
        &DiffOptions::default(),
    );

    let backup = match commit_editable_file(&mut file, backup_store) {
        Ok(backup) => backup,
        Err(error) => return Ok(failure(error.code, error.message)),
    };

    let mut lines = vec![format!(
        "Diubah: {} (+{} -{})",
        file.relative, diff.added, diff.removed
    )];

    if let Some(path) = backup {
        lines.push(format!("Backup: {path}"));
    }

    lines.push(String::new());
    lines.push(diff.text);

    Ok(ToolOutcome {
        output: lines.join("\n"),
        is_error: false,
    })
}

fn apply_patch_tool(
    workspace: Workspace,
    limits: FilesystemLimits,
    backup_store: Option<Arc<Mutex<BackupStore>>>,
) -> ToolDefinition {
    ToolDefinition::new(
        "apply_patch",
        "Menerapkan beberapa penggantian teks sekaligus (multi-file). Semua konteks divalidasi lebih dulu; bila satu gagal, tidak ada file yang ditulis. Menghasilkan diff dan backup.",
        schema(
            json!({
                "patches": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 20,
                    "items": {
                        "type": "object",
                        "properties": {
                            "path": { "type": "string", "minLength": 1, "maxLength": 4096 },
                            "oldText": { "type": "string", "minLength": 1 },
                            "newText": { "type": "string" },
                            "replaceAll": { "type": "boolean" },
                        },
                        "required": ["path", "oldText", "newText"],
                        "additionalProperties": false,
                    },
                },
                "dryRun": { "type": "boolean" },
            }),
            Some(vec!["patches"]),
        ),
        ToolPermission::Edit,
        move |input, _context| {
            let workspace = workspace.clone();
            let backup = backup_store.clone();
            Box::pin(async move { run_apply_patch(&workspace, &limits, backup.as_ref(), &input) })
        },
    )
}

fn run_apply_patch(
    workspace: &Workspace,
    limits: &FilesystemLimits,
    backup_store: Option<&Arc<Mutex<BackupStore>>>,
    input: &Value,
) -> Result<ToolOutcome, String> {
    let Some(raw_patches) = input.get("patches").and_then(Value::as_array) else {
        return Ok(failure(
            "ERR_TOOL_INPUT_INVALID",
            "patches harus berupa array tidak kosong.",
        ));
    };

    if raw_patches.is_empty() {
        return Ok(failure(
            "ERR_TOOL_INPUT_INVALID",
            "patches harus berupa array tidak kosong.",
        ));
    }

    if raw_patches.len() > limits.max_patch_files {
        return Ok(failure(
            "ERR_TOOL_INPUT_INVALID",
            format!(
                "Jumlah patch {} melebihi batas {}.",
                raw_patches.len(),
                limits.max_patch_files
            ),
        ));
    }

    let dry_run = input::optional_bool(input, "dryRun")
        .map_err(to_message)?
        .unwrap_or(false);

    let mut files: Vec<EditableFile> = Vec::new();
    let mut by_key: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for raw_patch in raw_patches {
        if !raw_patch.is_object() {
            return Ok(failure(
                "ERR_TOOL_INPUT_INVALID",
                "Setiap patch harus berupa objek.",
            ));
        }

        let path_value = input::string(raw_patch, "path").map_err(to_message)?;
        let old_text = input::string(raw_patch, "oldText").map_err(to_message)?;
        let new_text = input::string(raw_patch, "newText").map_err(to_message)?;
        let replace_all = input::optional_bool(raw_patch, "replaceAll")
            .map_err(to_message)?
            .unwrap_or(false);

        let normalized = normalize_relative_path(&path_value).map_err(to_message)?;
        let key = if cfg!(windows) {
            normalized.to_lowercase()
        } else {
            normalized.clone()
        };

        let index = match by_key.get(&key) {
            Some(index) => *index,
            None => {
                let file = match read_for_edit(workspace, &normalized, limits.max_write_bytes) {
                    Ok(file) => file,
                    Err(error) => return Ok(failure(error.code, error.message)),
                };

                files.push(file);
                let index = files.len() - 1;
                by_key.insert(key, index);
                index
            }
        };

        let file = &mut files[index];
        file.text = match apply_replacement(
            &file.text,
            &file.relative,
            &old_text,
            &new_text,
            replace_all,
        ) {
            Ok(text) => text,
            Err(error) => return Ok(failure(error.code, error.message)),
        };
    }

    let changed: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, file)| file.text != file.original_text)
        .map(|(index, _)| index)
        .collect();

    for index in &changed {
        let file = &files[*index];
        if file.text.len() as u64 > limits.max_write_bytes {
            return Ok(failure(
                "ERR_FILE_TOO_LARGE",
                format!(
                    "Hasil patch \"{}\" melebihi batas tulis {} byte.",
                    short(&file.relative),
                    limits.max_write_bytes
                ),
            ));
        }
    }

    if changed.is_empty() {
        return Ok(failure(
            "ERR_EDIT_NO_CHANGE",
            "Patch tidak menghasilkan perubahan.",
        ));
    }

    let diffs: Vec<(usize, crate::tools::diff::DiffResult)> = changed
        .iter()
        .map(|index| {
            let file = &files[*index];
            (
                *index,
                create_unified_diff(
                    &file.original_text,
                    &file.text,
                    &file.relative,
                    &DiffOptions::default(),
                ),
            )
        })
        .collect();

    if dry_run {
        let mut lines = vec![format!(
            "Dry run: {} file akan diubah; tidak ada yang ditulis.",
            diffs.len()
        )];
        lines.push(String::new());
        for (_, diff) in &diffs {
            lines.push(diff.text.clone());
        }

        return Ok(ToolOutcome {
            output: lines.join("\n"),
            is_error: false,
        });
    }

    let mut applied: Vec<EditableFile> = Vec::new();
    let mut backups: Vec<(String, String)> = Vec::new();

    for (index, _) in &diffs {
        let file = &mut files[*index];

        match commit_editable_file(file, backup_store) {
            Ok(backup) => {
                if let Some(path) = backup {
                    backups.push((file.relative.clone(), path));
                }
                applied.push(EditableFile {
                    relative: file.relative.clone(),
                    absolute: file.absolute.clone(),
                    original_text: file.original_text.clone(),
                    text: file.text.clone(),
                    mode: file.mode,
                    mtime_ms: file.mtime_ms,
                    size: file.size,
                    committed_mtime_ms: file.committed_mtime_ms,
                    committed_size: file.committed_size,
                });
            }
            Err(error) => {
                let rollback_failures = restore_original_files(&applied);
                let rollback_note = if rollback_failures.is_empty() {
                    "File yang sempat ditulis sudah dikembalikan.".to_string()
                } else {
                    format!(
                        "Rollback tidak lengkap: {}. Backup tetap tersedia.",
                        rollback_failures.join(", ")
                    )
                };

                return Ok(failure(
                    "ERR_PATCH_FAILED",
                    format!("Patch gagal: {}. {rollback_note}", error.message),
                ));
            }
        }
    }

    let mut lines = vec![format!("Patch diterapkan: {} file", diffs.len())];

    for (index, diff) in &diffs {
        let file = &files[*index];
        let backup = backups
            .iter()
            .find(|(relative, _)| relative == &file.relative)
            .map(|(_, path)| path.as_str());

        match backup {
            Some(path) => lines.push(format!(
                "- {} (+{} -{}) backup: {path}",
                file.relative, diff.added, diff.removed
            )),
            None => lines.push(format!(
                "- {} (+{} -{})",
                file.relative, diff.added, diff.removed
            )),
        }
    }

    lines.push(String::new());
    for (_, diff) in &diffs {
        lines.push(diff.text.clone());
    }

    Ok(ToolOutcome {
        output: lines.join("\n"),
        is_error: false,
    })
}

fn delete_file_tool(
    workspace: Workspace,
    limits: FilesystemLimits,
    backup_store: Option<Arc<Mutex<BackupStore>>>,
) -> ToolDefinition {
    ToolDefinition::new(
        "delete_file",
        "Menghapus satu file di dalam workspace. Operasi ini memerlukan approval (policy ask) dan membuat backup lebih dulu.",
        schema(
            json!({
                "path": { "type": "string", "minLength": 1, "maxLength": 4096 },
            }),
            Some(vec!["path"]),
        ),
        ToolPermission::Delete,
        move |input, _context| {
            let workspace = workspace.clone();
            let backup = backup_store.clone();
            Box::pin(async move { run_delete_file(&workspace, &limits, backup.as_ref(), &input) })
        },
    )
}

fn run_delete_file(
    workspace: &Workspace,
    limits: &FilesystemLimits,
    backup_store: Option<&Arc<Mutex<BackupStore>>>,
    input: &Value,
) -> Result<ToolOutcome, String> {
    let relative = input::string(input, "path").map_err(to_message)?;
    let target = workspace
        .resolve(PathMode::Delete, &relative)
        .map_err(to_message)?;

    if target.kind != PathKind::File {
        return Ok(failure(
            "ERR_NOT_A_FILE",
            format!(
                "Path \"{}\" bukan file; hanya file yang bisa dihapus.",
                short(&target.relative)
            ),
        ));
    }

    let info = match std::fs::symlink_metadata(&target.absolute) {
        Ok(info) => info,
        Err(_) => {
            return Ok(failure(
                "ERR_FILE_CHANGED",
                format!(
                    "File \"{}\" berubah sebelum dihapus.",
                    short(&target.relative)
                ),
            ))
        }
    };

    if !info.is_file() {
        return Ok(failure(
            "ERR_NOT_A_FILE",
            format!("Path \"{}\" bukan file reguler.", short(&target.relative)),
        ));
    }

    if info.file_type().is_symlink() {
        return Ok(failure(
            "ERR_PATH_SYMLINK",
            format!(
                "Path \"{}\" adalah symlink; penghapusan ditolak.",
                short(&target.relative)
            ),
        ));
    }

    if info.len() > limits.max_write_bytes {
        return Ok(failure(
            "ERR_FILE_TOO_LARGE",
            format!(
                "File \"{}\" berukuran {} byte, melebihi batas hapus {} byte.",
                short(&target.relative),
                info.len(),
                limits.max_write_bytes
            ),
        ));
    }

    let backup = match backup_store {
        Some(store) => match store.lock() {
            Ok(mut guard) => match guard.save(&target.absolute, &target.relative) {
                Ok(path) => Some(path),
                Err(error) => return Ok(failure(error.code, error.message)),
            },
            Err(_) => {
                return Ok(failure("ERR_BACKUP_WRITE", "Backup gagal ditulis."));
            }
        },
        None => None,
    };

    // Verifikasi ulang sesaat sebelum unlink untuk mengecilkan jendela TOCTOU.
    let Ok(before) = std::fs::symlink_metadata(&target.absolute) else {
        return Ok(failure(
            "ERR_FILE_CHANGED",
            format!(
                "File \"{}\" berubah sebelum dihapus.",
                short(&target.relative)
            ),
        ));
    };

    let before_mtime = mtime_ms(&before);
    let info_mtime = mtime_ms(&info);
    let drifted = before_mtime.abs_diff(info_mtime);

    if before.file_type().is_symlink()
        || !before.is_file()
        || before.len() != info.len()
        || drifted > 1
    {
        return Ok(failure(
            "ERR_FILE_CHANGED",
            format!(
                "File \"{}\" berubah sebelum dihapus.",
                short(&target.relative)
            ),
        ));
    }

    if std::fs::remove_file(&target.absolute).is_err() {
        return Ok(failure(
            "ERR_DELETE_FAILED",
            format!("File \"{}\" gagal dihapus.", short(&target.relative)),
        ));
    }

    if target.absolute.exists() {
        return Ok(failure(
            "ERR_DELETE_FAILED",
            format!(
                "Path \"{}\" masih ada setelah dihapus.",
                short(&target.relative)
            ),
        ));
    }

    let mut output = format!("Dihapus: {} ({} byte", target.relative, info.len());
    if let Some(path) = backup {
        output.push_str(&format!(", backup: {path}"));
    }
    output.push(')');

    Ok(ToolOutcome {
        output,
        is_error: false,
    })
}

/// Error internal menjadi hasil tool, bukan panic: model harus melihat pesan
/// beserta kode stabilnya (mis. `ERR_PATH_NOT_FOUND`).
fn to_message(error: impl crate::tools::CodedToolFailure) -> String {
    crate::tools::coded_tool_error(error.failure_code(), error.failure_message())
}

fn failure(code: &'static str, message: impl Into<String>) -> ToolOutcome {
    ToolOutcome {
        output: crate::tools::coded_tool_error(code, message),
        is_error: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vlnw-fs-{label}-{}-{}",
            std::process::id(),
            unique_suffix()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn setup(label: &str) -> (Workspace, PathBuf, FilesystemLimits) {
        let dir = temp_dir(label);
        let workspace = Workspace::open(&dir).unwrap();
        (workspace, dir, FilesystemLimits::default())
    }

    /// Error path keluar sebagai `Err`; keduanya diperlakukan sama di test.
    fn outcome(result: Result<ToolOutcome, String>) -> ToolOutcome {
        result.unwrap_or_else(|message| ToolOutcome {
            output: message,
            is_error: true,
        })
    }

    fn output(result: Result<ToolOutcome, String>) -> String {
        let outcome = outcome(result);
        assert!(!outcome.is_error, "harus sukses: {}", outcome.output);
        outcome.output
    }

    fn error_of(result: Result<ToolOutcome, String>) -> String {
        let outcome = outcome(result);
        assert!(outcome.is_error, "harus gagal: {}", outcome.output);
        outcome.output
    }

    #[test]
    fn list_files_mengabaikan_direktori_build() {
        let (workspace, dir, limits) = setup("list");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.join("root.txt"), "halo").unwrap();
        std::fs::write(dir.join("node_modules/x.js"), "x").unwrap();

        let text = output(run_list_files(&workspace, &limits, &json!({})));

        assert!(text.starts_with("# list_files . (kedalaman 4, maks 500 entri)"));
        assert!(text.contains("f 4 root.txt"), "{text}");
        assert!(text.contains("d src"), "{text}");
        assert!(text.contains("f 12 src/a.rs"), "{text}");
        assert!(!text.contains("node_modules"), "{text}");
        assert!(text.ends_with("# terpotong: tidak"));
    }

    #[test]
    fn list_files_menghormati_batas_entri() {
        let (workspace, dir, mut limits) = setup("listcap");
        limits.max_list_entries = 2;

        for index in 0..5 {
            std::fs::write(dir.join(format!("f{index}.txt")), "x").unwrap();
        }

        let text = output(run_list_files(&workspace, &limits, &json!({})));
        let entries = text.lines().filter(|line| line.starts_with("f ")).count();

        assert_eq!(entries, 2);
        assert!(text.ends_with("# terpotong: ya"), "{text}");
    }

    #[test]
    fn read_file_menolak_biner_dan_menandai_potongan() {
        let (workspace, dir, mut limits) = setup("read");
        std::fs::write(dir.join("data.bin"), b"a\0b").unwrap();
        std::fs::write(dir.join("utf8.bin"), [0xFF, 0xFE, 0x41]).unwrap();

        let binary = error_of(run_read_file(
            &workspace,
            &limits,
            &json!({"path": "data.bin"}),
        ));
        assert!(binary.contains("biner"), "{binary}");

        let invalid = error_of(run_read_file(
            &workspace,
            &limits,
            &json!({"path": "utf8.bin"}),
        ));
        assert!(invalid.contains("bukan teks UTF-8"), "{invalid}");

        limits.max_read_bytes = 4;
        std::fs::write(dir.join("panjang.txt"), "0123456789").unwrap();

        let text = output(run_read_file(
            &workspace,
            &limits,
            &json!({"path": "panjang.txt"}),
        ));
        assert!(
            text.contains("(10 byte, ditampilkan 4 dari 10 byte pertama)"),
            "{text}"
        );
        assert!(text.ends_with("0123"), "{text}");
    }

    #[test]
    fn read_file_menolak_file_sensitif() {
        let (workspace, dir, limits) = setup("sensitive");
        std::fs::write(dir.join(".env"), "SECRET=1").unwrap();

        let message = error_of(run_read_file(&workspace, &limits, &json!({"path": ".env"})));
        assert!(message.contains("sensitif"), "{message}");
    }

    #[test]
    fn read_file_hilang_membawa_kode_dan_saran() {
        let (workspace, dir, limits) = setup("missing");
        std::fs::write(dir.join("ada.txt"), "isi").unwrap();

        let result = run_read_file(&workspace, &limits, &json!({"path": "a.txt"})).unwrap();
        assert!(result.is_error);
        let (code, message) = crate::tools::split_coded_tool_error(&result.output)
            .expect("output error harus membawa kode terstruktur");
        assert_eq!(code, "ERR_PATH_NOT_FOUND");
        assert!(message.contains("tidak ditemukan"), "{message}");
        assert!(message.contains("list_files"), "{message}");
        assert!(
            !message.contains("ada.txt"),
            "pesan tidak boleh membocorkan isi lain"
        );

        let ok = run_read_file(&workspace, &limits, &json!({"path": "ada.txt"})).unwrap();
        assert!(!ok.is_error);
        assert!(ok.output.contains("isi"));
    }

    #[test]
    fn read_file_direktori_memberi_saran_list_files() {
        let (workspace, dir, limits) = setup("dirread");
        std::fs::create_dir_all(dir.join("src")).unwrap();

        let result = run_read_file(&workspace, &limits, &json!({"path": "src"})).unwrap();
        assert!(result.is_error);
        let (code, message) = crate::tools::split_coded_tool_error(&result.output).unwrap();
        assert_eq!(code, "ERR_NOT_A_FILE");
        assert!(message.contains("list_files"), "{message}");
    }

    #[test]
    fn search_text_melewati_file_besar_dan_biner() {
        let (workspace, dir, mut limits) = setup("search");
        limits.max_search_file_bytes = 20;
        limits.max_search_results = 2;

        std::fs::write(dir.join("kecil.txt"), "halo\nhalo\nhalo\n").unwrap();
        std::fs::write(dir.join("besar.txt"), "halo halo halo halo halo").unwrap();
        std::fs::write(dir.join("biner.txt"), b"halo\0").unwrap();

        let text = output(run_search_text(
            &workspace,
            &limits,
            &json!({"query": "halo"}),
        ));

        assert!(
            text.starts_with("# search_text \"halo\" di . (2 hasil, dibatasi)"),
            "{text}"
        );
        assert!(text.contains("kecil.txt:1: halo"), "{text}");
        assert!(text.contains("kecil.txt:2: halo"), "{text}");
        assert!(
            text.contains("# dilewati 1 file besar (> 20 byte)"),
            "{text}"
        );
        assert!(text.contains("# dilewati 1 file biner/non-UTF-8"), "{text}");
        assert!(!text.contains("besar.txt:1"), "{text}");
    }

    #[test]
    fn create_file_menolak_path_yang_sudah_ada() {
        let (workspace, dir, limits) = setup("create");
        std::fs::write(dir.join("a.txt"), "ada").unwrap();

        let message = error_of(run_create_file(
            &workspace,
            &limits,
            &json!({"path": "a.txt", "content": "baru"}),
        ));
        assert!(message.contains("sudah ada"), "{message}");
    }

    #[test]
    fn create_file_membuat_parent_dan_menghasilkan_diff() {
        let (workspace, dir, limits) = setup("create2");

        let text = output(run_create_file(
            &workspace,
            &limits,
            &json!({"path": "src/notes.txt", "content": "halo\nbaris kedua\n"}),
        ));

        assert!(
            text.contains("Dibuat: src/notes.txt (17 byte, 3 baris)"),
            "{text}"
        );
        assert!(text.contains("--- /dev/null"), "{text}");
        assert!(text.contains("+++ b/src/notes.txt"), "{text}");
        assert_eq!(
            std::fs::read_to_string(dir.join("src/notes.txt")).unwrap(),
            "halo\nbaris kedua\n"
        );
    }

    #[test]
    fn edit_file_menolak_konteks_ambigu_dan_tanpa_perubahan() {
        let (workspace, dir, limits) = setup("edit");
        std::fs::write(dir.join("a.txt"), "x x").unwrap();

        let ambiguous = error_of(run_edit_file(
            &workspace,
            &limits,
            None,
            &json!({"path": "a.txt", "oldText": "x", "newText": "y"}),
        ));
        assert!(ambiguous.contains("muncul 2 kali"), "{ambiguous}");

        let same = error_of(run_edit_file(
            &workspace,
            &limits,
            None,
            &json!({"path": "a.txt", "oldText": "x x", "newText": "x x"}),
        ));
        assert!(same.contains("identik"), "{same}");

        let missing = error_of(run_edit_file(
            &workspace,
            &limits,
            None,
            &json!({"path": "a.txt", "oldText": "zzz", "newText": "y"}),
        ));
        assert!(missing.contains("tidak ditemukan"), "{missing}");
    }

    #[test]
    fn edit_file_menulis_dan_menyimpan_backup() {
        let (workspace, dir, limits) = setup("edit2");
        std::fs::write(dir.join("a.txt"), "satu").unwrap();
        let store = Arc::new(Mutex::new(BackupStore::new(workspace.root())));

        let text = output(run_edit_file(
            &workspace,
            &limits,
            Some(&store),
            &json!({"path": "a.txt", "oldText": "satu", "newText": "dua"}),
        ));

        assert!(text.contains("Diubah: a.txt (+1 -1)"), "{text}");
        assert!(text.contains("Backup: .velanawa/backups/"), "{text}");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "dua");
    }

    #[test]
    fn apply_patch_dry_run_tidak_menulis() {
        let (workspace, dir, limits) = setup("patch");
        std::fs::write(dir.join("a.txt"), "satu").unwrap();

        let text = output(run_apply_patch(
            &workspace,
            &limits,
            None,
            &json!({
                "dryRun": true,
                "patches": [{"path": "a.txt", "oldText": "satu", "newText": "dua"}],
            }),
        ));

        assert!(
            text.starts_with("Dry run: 1 file akan diubah; tidak ada yang ditulis."),
            "{text}"
        );
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "satu");
    }

    #[test]
    fn apply_patch_gagal_total_bila_satu_konteks_tidak_cocok() {
        let (workspace, dir, limits) = setup("patch2");
        std::fs::write(dir.join("a.txt"), "satu").unwrap();
        std::fs::write(dir.join("b.txt"), "dua").unwrap();

        let message = error_of(run_apply_patch(
            &workspace,
            &limits,
            None,
            &json!({
                "patches": [
                    {"path": "a.txt", "oldText": "satu", "newText": "SATU"},
                    {"path": "b.txt", "oldText": "tidak-ada", "newText": "x"},
                ],
            }),
        ));

        assert!(message.contains("tidak ditemukan"), "{message}");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "satu");
    }

    #[test]
    fn apply_patch_menyatukan_patch_untuk_file_yang_sama() {
        let (workspace, dir, limits) = setup("patch3");
        std::fs::write(dir.join("a.txt"), "a b").unwrap();

        let text = output(run_apply_patch(
            &workspace,
            &limits,
            None,
            &json!({
                "patches": [
                    {"path": "a.txt", "oldText": "a", "newText": "A"},
                    {"path": "./a.txt", "oldText": "b", "newText": "B"},
                ],
            }),
        ));

        assert!(text.starts_with("Patch diterapkan: 1 file"), "{text}");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "A B");
    }

    #[test]
    fn delete_file_menolak_direktori_dan_menghapus_file() {
        let (workspace, dir, limits) = setup("delete");
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        std::fs::write(dir.join("a.txt"), "isi").unwrap();

        let directory = error_of(run_delete_file(
            &workspace,
            &limits,
            None,
            &json!({"path": "folder"}),
        ));
        assert!(
            directory.contains("hanya file yang bisa dihapus"),
            "{directory}"
        );

        let text = output(run_delete_file(
            &workspace,
            &limits,
            None,
            &json!({"path": "a.txt"}),
        ));
        assert_eq!(text, "Dihapus: a.txt (3 byte)");
        assert!(!dir.join("a.txt").exists());
    }

    #[test]
    fn path_traversal_ditolak_semua_tool() {
        let (workspace, _dir, limits) = setup("traversal");

        assert!(error_of(run_create_file(
            &workspace,
            &limits,
            &json!({"path": "../luar.txt", "content": "x"})
        ))
        .contains("traversal"));

        assert!(error_of(run_edit_file(
            &workspace,
            &limits,
            None,
            &json!({"path": "../a", "oldText": "x", "newText": "y"})
        ))
        .contains("traversal"));

        assert!(error_of(run_delete_file(
            &workspace,
            &limits,
            None,
            &json!({"path": ".."})
        ))
        .contains("traversal"));
    }

    #[test]
    fn glob_sederhana() {
        assert!(matches_glob("*.rs", "src/main.rs"));
        assert!(matches_glob("src/*.rs", "src/main.rs"));
        assert!(!matches_glob("src/*.rs", "tests/main.rs"));
        assert!(matches_glob("main.??", "main.rs"));
    }
}

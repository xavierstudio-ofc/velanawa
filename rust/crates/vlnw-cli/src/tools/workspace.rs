// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Path safety untuk semua tool filesystem.
//!
//! Paritas dengan `src/tools/workspace.ts`. Semua path dari model adalah data
//! tidak tepercaya: relatif terhadap workspace, tanpa `..`, tanpa symlink pada
//! operasi tulis/hapus, dan file sensitif (`.env`, private key, `.git`) tidak
//! pernah disentuh.

use std::path::{Component, Path, PathBuf};

pub const MAX_PATH_LENGTH: usize = 4_096;
pub const MAX_SEGMENT_LENGTH: usize = 255;

const SENSITIVE_DIRECTORIES: [&str; 6] = [".git", ".ssh", ".aws", ".gnupg", ".velanawa", ".docker"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSafetyError {
    pub code: &'static str,
    pub message: String,
}

impl PathSafetyError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for PathSafetyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for PathSafetyError {}

fn short(value: &str) -> String {
    if value.chars().count() <= 120 {
        value.to_string()
    } else {
        let cut: String = value.chars().take(117).collect();
        format!("{cut}...")
    }
}

fn is_control(character: char) -> bool {
    matches!(character, '\u{0}'..='\u{1f}' | '\u{7f}')
}

fn is_bidi(character: char) -> bool {
    matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn is_forbidden_segment_char(character: char) -> bool {
    matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*')
}

fn is_reserved_name(segment: &str) -> bool {
    let name = segment
        .split_once('.')
        .map_or(segment, |(head, _)| head)
        .to_ascii_lowercase();

    matches!(
        name.as_str(),
        "con" | "prn" | "aux" | "nul" | "clock$" | "conin$" | "conout$"
    ) || (name.len() == 4
        && (name.starts_with("com") || name.starts_with("lpt"))
        && name.as_bytes()[3].is_ascii_digit())
}

/// Menormalkan path relatif dari model; `"."` berarti root workspace.
pub fn normalize_relative_path(raw: &str) -> Result<String, PathSafetyError> {
    if raw.is_empty() {
        return Err(PathSafetyError::new(
            "ERR_PATH_INVALID",
            "Path tidak boleh kosong.",
        ));
    }

    if raw.chars().count() > MAX_PATH_LENGTH {
        return Err(PathSafetyError::new(
            "ERR_PATH_TOO_LONG",
            format!("Path melebihi {MAX_PATH_LENGTH} karakter."),
        ));
    }

    if raw
        .chars()
        .any(|character| is_control(character) || is_bidi(character))
    {
        return Err(PathSafetyError::new(
            "ERR_PATH_CONTROL_CHARACTER",
            "Path mengandung karakter kontrol atau override arah teks.",
        ));
    }

    // Backslash diperlakukan sebagai pemisah di semua OS agar trik Windows
    // tidak berubah menjadi nama file aneh di POSIX.
    let unified = raw.replace('\\', "/");

    if unified.starts_with('/') {
        return Err(PathSafetyError::new(
            "ERR_PATH_ABSOLUTE",
            "Path absolut tidak diizinkan; gunakan path relatif.",
        ));
    }

    let bytes = unified.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(PathSafetyError::new(
            "ERR_PATH_ABSOLUTE",
            "Drive letter tidak diizinkan.",
        ));
    }

    let mut segments: Vec<&str> = Vec::new();

    for segment in unified.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }

        if segment == ".." {
            return Err(PathSafetyError::new(
                "ERR_PATH_TRAVERSAL",
                "Path traversal \"..\" ditolak.",
            ));
        }

        if segment.chars().count() > MAX_SEGMENT_LENGTH {
            return Err(PathSafetyError::new(
                "ERR_PATH_TOO_LONG",
                format!("Nama segmen melebihi {MAX_SEGMENT_LENGTH} karakter."),
            ));
        }

        if segment.chars().any(is_forbidden_segment_char) {
            return Err(PathSafetyError::new(
                "ERR_PATH_INVALID_CHARACTER",
                format!(
                    "Nama \"{}\" mengandung karakter yang tidak diizinkan.",
                    short(segment)
                ),
            ));
        }

        if segment.ends_with('.') || segment.ends_with(' ') {
            return Err(PathSafetyError::new(
                "ERR_PATH_TRAILING_CHARACTER",
                format!(
                    "Nama \"{}\" tidak boleh berakhir dengan titik atau spasi.",
                    short(segment)
                ),
            ));
        }

        if is_reserved_name(segment) {
            return Err(PathSafetyError::new(
                "ERR_PATH_RESERVED_NAME",
                format!(
                    "Nama \"{}\" adalah nama device Windows yang dicadangkan.",
                    short(segment)
                ),
            ));
        }

        segments.push(segment);
    }

    Ok(if segments.is_empty() {
        ".".to_string()
    } else {
        segments.join("/")
    })
}

fn is_sensitive_directory(segment: &str) -> bool {
    SENSITIVE_DIRECTORIES.contains(&segment.to_ascii_lowercase().as_str())
}

/// `true` bila path menyentuh file/direktori sensitif.
pub fn is_sensitive_path(relative: &str) -> bool {
    let normalized = relative.replace('\\', "/");
    let segments: Vec<&str> = normalized
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();

    if segments.is_empty() {
        return false;
    }

    if segments[..segments.len() - 1]
        .iter()
        .any(|segment| is_sensitive_directory(segment))
    {
        return true;
    }

    let basename = segments[segments.len() - 1];
    let lower = basename.to_ascii_lowercase();

    if lower == ".env" {
        return true;
    }

    if let Some(rest) = lower.strip_prefix(".env.") {
        return !matches!(rest, "example" | "sample" | "template");
    }

    if is_sensitive_basename(&lower) {
        return true;
    }

    segments
        .iter()
        .any(|segment| is_sensitive_directory(segment))
}

fn is_sensitive_basename(lower: &str) -> bool {
    if matches!(lower, ".npmrc" | ".netrc" | ".pgpass") {
        return true;
    }

    for prefix in ["credential", "credentials", "secret", "secrets"] {
        if lower == prefix || lower.starts_with(&format!("{prefix}.")) {
            return true;
        }
    }

    let key_prefix = lower.starts_with("id_");
    if key_prefix {
        let rest = &lower[3..];
        for kind in ["rsa", "dsa", "ecdsa", "ed25519"] {
            if rest == kind || rest.starts_with(&format!("{kind}.")) {
                return true;
            }
        }
    }

    for extension in [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".asc",
        ".gpg",
    ] {
        if lower.ends_with(extension) {
            return true;
        }
    }

    false
}

/// Membandingkan komponen path dengan toleransi huruf besar/kecil di Windows.
fn same_component(left: &Component<'_>, right: &Component<'_>) -> bool {
    let left = left.as_os_str().to_string_lossy();
    let right = right.as_os_str().to_string_lossy();

    if cfg!(windows) {
        left.eq_ignore_ascii_case(&right)
    } else {
        left == right
    }
}

/// Memastikan `target` berada di dalam `root` secara leksikal.
pub fn assert_inside(root: &Path, target: &Path) -> Result<(), PathSafetyError> {
    let root_components: Vec<Component<'_>> = root.components().collect();
    let target_components: Vec<Component<'_>> = target.components().collect();

    if target_components.len() < root_components.len() {
        return Err(PathSafetyError::new(
            "ERR_PATH_ESCAPE",
            "Path keluar dari workspace dan ditolak.",
        ));
    }

    for (index, component) in root_components.iter().enumerate() {
        if !same_component(component, &target_components[index]) {
            return Err(PathSafetyError::new(
                "ERR_PATH_ESCAPE",
                "Path keluar dari workspace dan ditolak.",
            ));
        }
    }

    if target_components[root_components.len()..]
        .iter()
        .any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(PathSafetyError::new(
            "ERR_PATH_ESCAPE",
            "Path keluar dari workspace dan ditolak.",
        ));
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathMode {
    Read,
    List,
    Create,
    Edit,
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    File,
    Directory,
    Other,
    Missing,
}

#[derive(Debug, Clone)]
pub struct ResolvedTarget {
    /// Path relatif ternormalisasi (pemisah `/`).
    pub relative: String,
    pub absolute: PathBuf,
    pub exists: bool,
    pub kind: PathKind,
}

fn kind_of(metadata: &std::fs::Metadata) -> PathKind {
    if metadata.is_file() {
        PathKind::File
    } else if metadata.is_dir() {
        PathKind::Directory
    } else {
        PathKind::Other
    }
}

/// `std::fs::canonicalize` di Windows mengembalikan prefix `\\?\`; Node's
/// `realpath` tidak, jadi prefix itu dibuang agar pesan dan perbandingan sama.
fn plain_canonical(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();

    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }

    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest.to_string());
    }

    path
}

/// Workspace dengan root kanonik; root dibaca sekali saat dibuka.
#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    pub fn open(root_directory: &Path) -> Result<Self, PathSafetyError> {
        let metadata = std::fs::symlink_metadata(root_directory).map_err(|error| {
            PathSafetyError::new(
                "ERR_WORKSPACE_UNAVAILABLE",
                format!(
                    "Workspace tidak dapat diakses: {}.",
                    error.raw_os_error().map_or("unknown".to_string(), |code| {
                        std::io::Error::from_raw_os_error(code)
                            .kind()
                            .to_string()
                            .to_ascii_uppercase()
                    })
                ),
            )
        })?;

        if !metadata.is_dir() {
            return Err(PathSafetyError::new(
                "ERR_WORKSPACE_NOT_DIRECTORY",
                "Workspace harus berupa direktori.",
            ));
        }

        let real = std::fs::canonicalize(root_directory).map_err(|_| {
            PathSafetyError::new(
                "ERR_WORKSPACE_UNAVAILABLE",
                "Workspace tidak dapat diakses.",
            )
        })?;

        Ok(Self {
            root: plain_canonical(real),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve path relatif untuk satu operasi.
    pub fn resolve(&self, mode: PathMode, input: &str) -> Result<ResolvedTarget, PathSafetyError> {
        let relative = normalize_relative_path(input)?;

        if relative == "." && mode != PathMode::List {
            return Err(PathSafetyError::new(
                "ERR_PATH_FILE_REQUIRED",
                "Operasi ini membutuhkan path file.",
            ));
        }

        let lexical = if relative == "." {
            self.root.clone()
        } else {
            self.root
                .join(relative.replace('/', std::path::MAIN_SEPARATOR_STR))
        };
        assert_inside(&self.root, &lexical)?;

        let metadata = match std::fs::symlink_metadata(&lexical) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if mode != PathMode::Create {
                    return Err(PathSafetyError::new(
                        "ERR_PATH_NOT_FOUND",
                        format!("Path \"{}\" tidak ditemukan.", short(&relative)),
                    ));
                }

                self.assert_parent_chain(&lexical)?;
                self.assert_not_sensitive(&relative)?;
                return Ok(ResolvedTarget {
                    relative,
                    absolute: lexical,
                    exists: false,
                    kind: PathKind::Missing,
                });
            }
            Err(_) => {
                return Err(PathSafetyError::new(
                    "ERR_PATH_INSPECTION_FAILED",
                    "Path tidak dapat diperiksa.",
                ))
            }
        };

        if mode == PathMode::Create {
            return Err(PathSafetyError::new(
                "ERR_PATH_EXISTS",
                format!(
                    "Path \"{}\" sudah ada; gunakan edit_file.",
                    short(&relative)
                ),
            ));
        }

        if metadata.file_type().is_symlink() && mode != PathMode::Read {
            return Err(PathSafetyError::new(
                "ERR_PATH_SYMLINK",
                format!(
                    "Path \"{}\" adalah symlink; operasi tulis/hapus ditolak.",
                    short(&relative)
                ),
            ));
        }

        if matches!(mode, PathMode::Read | PathMode::List) {
            self.assert_not_sensitive(&relative)?;

            let real = plain_canonical(std::fs::canonicalize(&lexical).map_err(|error| {
                PathSafetyError::new(
                    "ERR_PATH_SYMLINK",
                    format!(
                        "Symlink tidak dapat di-resolve ({}).",
                        error.kind().to_string().to_ascii_uppercase()
                    ),
                )
            })?);

            assert_inside(&self.root, &real)?;
            self.assert_not_sensitive(&to_relative(&self.root, &real))?;

            let real_metadata = std::fs::symlink_metadata(&real).map_err(|_| {
                PathSafetyError::new(
                    "ERR_PATH_NOT_FOUND",
                    format!("Path \"{}\" tidak ditemukan.", short(&relative)),
                )
            })?;

            return Ok(ResolvedTarget {
                relative,
                absolute: real,
                exists: true,
                kind: kind_of(&real_metadata),
            });
        }

        self.assert_not_sensitive(&relative)?;
        self.assert_parent_chain(&lexical)?;

        Ok(ResolvedTarget {
            relative,
            absolute: lexical,
            exists: true,
            kind: kind_of(&metadata),
        })
    }

    /// Path relatif POSIX dari path absolut di dalam workspace.
    pub fn to_relative(&self, absolute: &Path) -> String {
        to_relative(&self.root, absolute)
    }

    fn assert_not_sensitive(&self, relative: &str) -> Result<(), PathSafetyError> {
        if relative != "." && is_sensitive_path(relative) {
            return Err(PathSafetyError::new(
                "ERR_PATH_SENSITIVE",
                format!(
                    "Path \"{}\" adalah file sensitif dan ditolak.",
                    short(relative)
                ),
            ));
        }

        Ok(())
    }

    /// Menolak symlink pada parent yang sudah ada; parent yang belum ada boleh.
    fn assert_parent_chain(&self, absolute: &Path) -> Result<(), PathSafetyError> {
        let Some(parent) = absolute.parent() else {
            return Ok(());
        };

        let Ok(relative) = parent.strip_prefix(&self.root) else {
            return Err(PathSafetyError::new(
                "ERR_PATH_ESCAPE",
                "Path keluar dari workspace dan ditolak.",
            ));
        };

        let mut current = self.root.clone();

        for segment in relative.components() {
            current.push(segment);

            let metadata = match std::fs::symlink_metadata(&current) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(_) => {
                    return Err(PathSafetyError::new(
                        "ERR_PATH_INSPECTION_FAILED",
                        "Parent path tidak dapat diperiksa.",
                    ))
                }
            };

            if metadata.file_type().is_symlink() {
                return Err(PathSafetyError::new(
                    "ERR_PATH_SYMLINK",
                    "Parent path adalah symlink; operasi ditolak.",
                ));
            }

            if !metadata.is_dir() {
                return Err(PathSafetyError::new(
                    "ERR_PATH_PARENT_NOT_DIRECTORY",
                    "Parent path bukan direktori.",
                ));
            }
        }

        Ok(())
    }
}

fn to_relative(root: &Path, absolute: &Path) -> String {
    let relative = absolute.strip_prefix(root).unwrap_or(absolute);
    relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_workspace(label: &str) -> (Workspace, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "vlnw-ws-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let workspace = Workspace::open(&dir).unwrap();
        (workspace, dir)
    }

    #[test]
    fn normalisasi_menolak_traversal_dan_absolut() {
        assert_eq!(normalize_relative_path("a/./b").unwrap(), "a/b");
        assert_eq!(
            normalize_relative_path("").unwrap_err().code,
            "ERR_PATH_INVALID"
        );
        assert_eq!(
            normalize_relative_path("../x").unwrap_err().code,
            "ERR_PATH_TRAVERSAL"
        );
        assert_eq!(
            normalize_relative_path("/etc/passwd").unwrap_err().code,
            "ERR_PATH_ABSOLUTE"
        );
        assert_eq!(
            normalize_relative_path("C:/x").unwrap_err().code,
            "ERR_PATH_ABSOLUTE"
        );
        assert_eq!(normalize_relative_path("a\\b").unwrap(), "a/b");
    }

    #[test]
    fn normalisasi_menolak_nama_berbahaya() {
        assert_eq!(
            normalize_relative_path("a*b").unwrap_err().code,
            "ERR_PATH_INVALID_CHARACTER"
        );
        // "a:b" diperlakukan seperti drive letter, sama dengan versi Node.
        assert_eq!(
            normalize_relative_path("a:b").unwrap_err().code,
            "ERR_PATH_ABSOLUTE"
        );
        assert_eq!(
            normalize_relative_path("nama.").unwrap_err().code,
            "ERR_PATH_TRAILING_CHARACTER"
        );
        assert_eq!(
            normalize_relative_path("CON.txt").unwrap_err().code,
            "ERR_PATH_RESERVED_NAME"
        );
        assert_eq!(
            normalize_relative_path("a\u{202e}b").unwrap_err().code,
            "ERR_PATH_CONTROL_CHARACTER"
        );
        assert_eq!(normalize_relative_path(".").unwrap(), ".");
    }

    #[test]
    fn path_sensitif_dikenali() {
        for path in [
            ".env",
            ".env.local",
            "config/credentials.json",
            "keys/id_rsa",
            "cert.pem",
            ".git/config",
            "a/.ssh/id_ed25519",
        ] {
            assert!(is_sensitive_path(path), "{path} harus sensitif");
        }

        for path in [".env.example", "src/main.rs", "README.md"] {
            assert!(!is_sensitive_path(path), "{path} tidak sensitif");
        }
    }

    #[test]
    fn read_dan_create_berperilaku_berbeda() {
        let (workspace, dir) = temp_workspace("readcreate");
        std::fs::write(dir.join("ada.txt"), "halo").unwrap();
        std::fs::write(dir.join(".env"), "RAHASIA=1").unwrap();

        let target = workspace.resolve(PathMode::Read, "ada.txt").unwrap();
        assert_eq!(target.kind, PathKind::File);

        assert_eq!(
            workspace
                .resolve(PathMode::Create, "ada.txt")
                .unwrap_err()
                .code,
            "ERR_PATH_EXISTS"
        );

        assert_eq!(
            workspace
                .resolve(PathMode::Read, "hilang.txt")
                .unwrap_err()
                .code,
            "ERR_PATH_NOT_FOUND"
        );

        let created = workspace.resolve(PathMode::Create, "baru.txt").unwrap();
        assert!(!created.exists);
        assert_eq!(created.kind, PathKind::Missing);

        assert_eq!(
            workspace.resolve(PathMode::Read, ".env").unwrap_err().code,
            "ERR_PATH_SENSITIVE"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn titik_hanya_untuk_list() {
        let (workspace, dir) = temp_workspace("dot");
        assert_eq!(
            workspace.resolve(PathMode::Read, ".").unwrap_err().code,
            "ERR_PATH_FILE_REQUIRED"
        );
        assert!(workspace.resolve(PathMode::List, ".").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

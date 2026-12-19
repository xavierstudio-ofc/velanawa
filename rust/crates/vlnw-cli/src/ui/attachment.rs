// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Lampiran file untuk satu instruksi.
//!
//! Paritas dengan `src/cli/ui/attachment.ts`: semua tipe diterima (termasuk
//! mp4); teks <= 64 KB di-inline, sisanya dirujuk lewat path absolut + ukuran.

use std::path::{Path, PathBuf};

/// Batas isi teks yang di-inline ke prompt.
pub const MAX_INLINE_BYTES: u64 = 64 * 1024;

const TEXT_EXTENSIONS: [&str; 48] = [
    "txt", "md", "markdown", "json", "jsonl", "yaml", "yml", "toml", "ini", "env", "csv", "tsv",
    "log", "xml", "html", "css", "scss", "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "rb", "go",
    "rs", "java", "kt", "swift", "c", "h", "cpp", "hpp", "cs", "php", "sh", "ps1", "bat", "sql",
    "lua", "r", "dart", "vue", "svelte", "diff", "patch", "svg",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Text,
    Image,
    Video,
    Audio,
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// Path absolut; dipakai untuk membaca ulang saat prompt dikirim.
    pub path: PathBuf,
    pub name: String,
    pub bytes: u64,
    pub mime: String,
    pub kind: AttachmentKind,
}

/// Ekstensi huruf kecil tanpa titik.
pub fn extension_of(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn mime_of(path: &Path) -> String {
    let mime = match extension_of(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "7z" => "application/x-7z-compressed",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "exe" => "application/vnd.microsoft.portable-executable",
        _ => "application/octet-stream",
    };
    mime.to_string()
}

pub fn kind_of(path: &Path) -> AttachmentKind {
    let mime = mime_of(path);
    if mime.starts_with("image/") {
        return AttachmentKind::Image;
    }
    if mime.starts_with("video/") {
        return AttachmentKind::Video;
    }
    if mime.starts_with("audio/") {
        return AttachmentKind::Audio;
    }

    let extension = extension_of(path);
    if TEXT_EXTENSIONS.contains(&extension.as_str()) {
        AttachmentKind::Text
    } else {
        AttachmentKind::Binary
    }
}

/// Ukuran yang enak dibaca, misalnya `1.4 MB`.
pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let units = ["KB", "MB", "GB", "TB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    let text = if value >= 10.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    format!("{text} {}", units[unit])
}

/// Memvalidasi dan membaca metadata file; path relatif dari workspace.
pub fn inspect_attachment(input: &str, workspace: &Path) -> Result<Attachment, String> {
    if input.trim().is_empty() {
        return Err("Nama file kosong.".to_string());
    }

    let raw = PathBuf::from(input.trim());
    let path = if raw.is_absolute() {
        raw
    } else {
        workspace.join(raw)
    };

    let Ok(info) = std::fs::metadata(&path) else {
        return Err(format!("File tidak ditemukan: {input}"));
    };

    if !info.is_file() {
        return Err(format!("Bukan file biasa: {input}"));
    }

    if info.len() == 0 {
        return Err(format!("File kosong: {input}"));
    }

    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| input.to_string());

    Ok(Attachment {
        mime: mime_of(&path),
        kind: kind_of(&path),
        path,
        name,
        bytes: info.len(),
    })
}

/// Merangkai lampiran menjadi bagian prompt.
pub fn render_attachments(attachments: &[Attachment]) -> String {
    if attachments.is_empty() {
        return String::new();
    }

    let mut blocks = vec!["Lampiran dari pengguna:".to_string()];

    for (index, item) in attachments.iter().enumerate() {
        let label = format!(
            "{}. {} ({}, {})",
            index + 1,
            item.name,
            item.mime,
            format_bytes(item.bytes)
        );

        if item.kind == AttachmentKind::Text && item.bytes <= MAX_INLINE_BYTES {
            if let Ok(text) = std::fs::read_to_string(&item.path) {
                blocks.push(format!("{label}\n```\n{text}\n```"));
                continue;
            }
        }

        blocks.push(format!("{label}\npath: {}", item.path.to_string_lossy()));
    }

    format!("{}\n", blocks.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vlnw-attach-{label}-{}-{}",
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
    fn ukuran_diformat() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1536 * 1024), "1.5 MB");
    }

    #[test]
    fn mp4_dikenali_video() {
        let attachment = kind_of(Path::new("video.mp4"));
        assert_eq!(attachment, AttachmentKind::Video);
        assert_eq!(mime_of(Path::new("video.mp4")), "video/mp4");
    }

    #[test]
    fn teks_di_inline_dan_biner_dirujuk() {
        let dir = temp_dir("render");
        std::fs::write(dir.join("catatan.md"), "isi penting").unwrap();
        std::fs::write(dir.join("gambar.png"), [0u8, 1, 2]).unwrap();

        let text = inspect_attachment("catatan.md", &dir).unwrap();
        let image = inspect_attachment("gambar.png", &dir).unwrap();
        assert_eq!(text.kind, AttachmentKind::Text);
        assert_eq!(image.kind, AttachmentKind::Image);

        let rendered = render_attachments(&[text, image]);
        assert!(rendered.contains("isi penting"));
        assert!(rendered.contains("path: "));
    }

    #[test]
    fn file_kosong_ditolak() {
        let dir = temp_dir("empty");
        std::fs::write(dir.join("kosong.txt"), "").unwrap();
        assert!(inspect_attachment("kosong.txt", &dir).is_err());
        assert!(inspect_attachment("tidak-ada.txt", &dir).is_err());
    }
}

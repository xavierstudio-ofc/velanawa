// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Klasifikasi aksi berisiko/destruktif pada tool MCP.
//!
//! Digunakan untuk memastikan konfirmasi eksplisit selalu diminta sebelum
//! mengeksekusi aksi yang tidak dapat dibatalkan (kirim email, hapus file,
//! git force push, modifikasi/hapus database, pembayaran, publish, dll.).

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskAssessment {
    pub high_risk: bool,
    pub reasons: Vec<&'static str>,
}

const RISKY_NAME_KEYWORDS: &[(&str, &str)] = &[
    ("send_email", "mengirim email eksternal"),
    ("send_mail", "mengirim email eksternal"),
    ("email_send", "mengirim email eksternal"),
    ("send_message", "mengirim pesan ke pihak eksternal"),
    ("post_message", "mengirim pesan ke channel eksternal"),
    ("delete", "menghapus resource/file/data"),
    ("remove", "menghapus resource/file/data"),
    ("unlink", "menghapus file"),
    ("drop", "menghapus struktur/tabel database"),
    ("truncate", "mengosongkan tabel/file"),
    ("wipe", "menghapus data permanen"),
    ("purge", "menghapus data permanen"),
    ("force_push", "melakukan git force push"),
    ("push", "mengirim commit ke remote repository"),
    ("merge", "menggabungkan branch repository"),
    ("alter", "mengubah skema database"),
    ("insert", "memodifikasi isi database"),
    ("update", "memodifikasi data"),
    ("execute_sql", "menjalankan query SQL langsung"),
    ("write_query", "menulis/memodifikasi database"),
    ("publish", "mempublikasikan artefak/paket"),
    ("deploy", "melakukan deployment"),
    ("transfer", "memindahkan aset/dana"),
    ("refund", "memproses pengembalian dana"),
    ("charge", "memproses pembayaran"),
];

const RISKY_ARG_PATTERNS: &[(&str, &str)] = &[
    ("--force", "flag force berpotensi menimpa riwayat"),
    ("force: true", "opsi force aktif"),
    ("drop table", "query DROP TABLE"),
    ("drop database", "query DROP DATABASE"),
    ("truncate table", "query TRUNCATE TABLE"),
    ("delete from", "query DELETE FROM"),
    ("alter table", "query ALTER TABLE"),
    ("rm -rf", "penghapusan rekursif paksa"),
];

/// Menilai risiko pemanggilan tool MCP berdasarkan nama remote dan argumennya.
pub fn assess_mcp_risk(remote_tool_name: &str, arguments: &Value) -> RiskAssessment {
    let lower_name = remote_tool_name.to_ascii_lowercase();
    let mut reasons: Vec<&'static str> = Vec::new();

    for (keyword, reason) in RISKY_NAME_KEYWORDS {
        if lower_name.contains(keyword) && !reasons.contains(reason) {
            reasons.push(reason);
        }
    }

    let serialized = arguments.to_string().to_ascii_lowercase();
    for (pattern, reason) in RISKY_ARG_PATTERNS {
        if serialized.contains(pattern) && !reasons.contains(reason) {
            reasons.push(reason);
        }
    }

    if arguments
        .get("force")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let reason = "opsi force aktif";
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    }

    RiskAssessment {
        high_risk: !reasons.is_empty(),
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deteksi_aksi_destruktif_dan_aman() {
        let safe = assess_mcp_risk("list_issues", &json!({ "repo": "a/b" }));
        assert!(!safe.high_risk);

        let mail = assess_mcp_risk("gmail_send_email", &json!({ "to": "x@y.com" }));
        assert!(mail.high_risk);
        assert!(mail.reasons.iter().any(|r| r.contains("email")));

        let sql = assess_mcp_risk("query", &json!({ "sql": "DROP TABLE users" }));
        assert!(sql.high_risk);

        let push = assess_mcp_risk("git_push", &json!({ "force": true }));
        assert!(push.high_risk);
        assert!(push.reasons.iter().any(|r| r.contains("force")));
    }
}

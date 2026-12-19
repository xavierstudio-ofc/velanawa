// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Parser Server-Sent Events yang sadar batas ukuran.
//!
//! Paritas dengan `src/provider/sse.ts`. Baris diproses bertahap sehingga chunk
//! yang terpotong di tengah baris tetap aman, komentar (`:`) diabaikan, dan
//! server yang tidak mengirim baris kosong terakhir tetap menghasilkan event.

use crate::provider::errors::{Category, ProviderError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

#[derive(Debug, Default)]
pub struct Pending {
    event: Option<String>,
    id: Option<String>,
    data: Vec<String>,
}

impl Pending {
    fn take(&mut self) -> Option<SseEvent> {
        if self.data.is_empty() && self.event.is_none() {
            return None;
        }

        let event = SseEvent {
            event: self.event.take(),
            data: self.data.join("\n"),
            id: self.id.take(),
        };
        self.data.clear();
        Some(event)
    }

    /// Memproses satu baris tanpa `\n` (dan tanpa `\r` akhir).
    fn feed(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }

        if line.starts_with(':') {
            return;
        }

        let (field, raw_value) = match line.split_once(':') {
            Some((field, value)) => (field, value),
            None => (line, ""),
        };
        let value = raw_value.strip_prefix(' ').unwrap_or(raw_value);

        match field {
            "data" => self.data.push(value.to_string()),
            "event" => self.event = Some(value.to_string()),
            "id" => self.id = Some(value.to_string()),
            _ => {}
        }
    }
}

/// Mengumpan satu potongan bytes; hasilkan event yang sudah lengkap.
///
/// `pending` milik pemanggil supaya state bertahan antar chunk. Buffer teks
/// juga milik pemanggil (`buffer`) sehingga potongan multi-byte UTF-8 yang
/// terbelah tidak merusak teks.
pub fn feed(
    pending: &mut Pending,
    buffer: &mut String,
    decoder: &mut Utf8Stream,
    chunk: &[u8],
    events: &mut Vec<SseEvent>,
) {
    buffer.push_str(&decoder.push(chunk));

    let mut start = 0usize;
    while let Some(offset) = buffer[start..].find('\n') {
        let end = start + offset;
        let line = buffer[start..end].trim_end_matches('\r');
        pending.feed(line);

        if line.is_empty() {
            if let Some(event) = pending.take() {
                events.push(event);
            }
        }

        start = end + 1;
    }

    buffer.drain(..start);
}

/// Menutup stream: sisa baris tanpa `\n` tetap diproses.
pub fn finish(
    pending: &mut Pending,
    buffer: &mut String,
    decoder: &mut Utf8Stream,
    events: &mut Vec<SseEvent>,
) {
    buffer.push_str(&decoder.finish());

    for line in buffer.split('\n') {
        let clean = line.trim_end_matches('\r');
        // Hanya baris `data:` yang diambil, sama seperti versi Node.
        if let Some(value) = clean.strip_prefix("data:") {
            pending.data.push(value.trim_start().to_string());
        }
    }
    buffer.clear();

    if let Some(event) = pending.take() {
        events.push(event);
    }
}

/// Dekoder UTF-8 bertahap: byte yang belum lengkap disimpan sampai chunk
/// berikutnya, sehingga emoji/karakter multibyte tidak pecah.
#[derive(Debug, Default)]
pub struct Utf8Stream {
    carry: Vec<u8>,
}

impl Utf8Stream {
    pub fn push(&mut self, chunk: &[u8]) -> String {
        self.carry.extend_from_slice(chunk);
        let valid_up_to = match std::str::from_utf8(&self.carry) {
            Ok(text) => {
                let owned = text.to_string();
                self.carry.clear();
                return owned;
            }
            Err(error) => error.valid_up_to(),
        };

        let complete = String::from_utf8_lossy(&self.carry[..valid_up_to]).to_string();
        self.carry.drain(..valid_up_to);
        complete
    }

    pub fn finish(&mut self) -> String {
        let text = String::from_utf8_lossy(&self.carry).to_string();
        self.carry.clear();
        text
    }
}

/// Pemeriksaan batas ukuran respons streaming.
pub fn guard_bytes(received: usize, max_bytes: usize) -> Result<(), ProviderError> {
    if received > max_bytes {
        return Err(ProviderError::new(
            Category::ResponseTooLarge,
            "Respons streaming melebihi batas ukuran.",
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_all(chunks: &[&str]) -> Vec<SseEvent> {
        let mut pending = Pending::default();
        let mut buffer = String::new();
        let mut decoder = Utf8Stream::default();
        let mut events = Vec::new();

        for chunk in chunks {
            feed(
                &mut pending,
                &mut buffer,
                &mut decoder,
                chunk.as_bytes(),
                &mut events,
            );
        }

        finish(&mut pending, &mut buffer, &mut decoder, &mut events);
        events
    }

    #[test]
    fn data_sederhana_menghasilkan_satu_event() {
        let events = parse_all(&["data: halo\n\n"]);
        assert_eq!(
            events,
            vec![SseEvent {
                event: None,
                data: "halo".into(),
                id: None
            }]
        );
    }

    #[test]
    fn event_dan_id_dibaca() {
        let events = parse_all(&["event: delta\nid: 7\ndata: x\n\n"]);
        assert_eq!(events[0].event.as_deref(), Some("delta"));
        assert_eq!(events[0].id.as_deref(), Some("7"));
    }

    #[test]
    fn komentar_diabaikan() {
        let events = parse_all(&[":keepalive\ndata: x\n\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "x");
    }

    #[test]
    fn chunk_terpotong_tengah_baris_aman() {
        let events = parse_all(&["da", "ta: ha", "lo\n", "\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "halo");
    }

    #[test]
    fn multifield_data_digabung_dengan_newline() {
        let events = parse_all(&["data: a\ndata: b\n\n"]);
        assert_eq!(events[0].data, "a\nb");
    }

    #[test]
    fn tanpa_baris_kosong_penutup_tetap_dikirim() {
        let events = parse_all(&["data: sisa"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "sisa");
    }

    #[test]
    fn crlf_ditangani() {
        let events = parse_all(&["data: x\r\n\r\n"]);
        assert_eq!(events[0].data, "x");
    }

    #[test]
    fn utf8_multibyte_terbelah_tidak_rusak() {
        // "é" = 0xC3 0xA9, dipisah ke dua chunk.
        let mut pending = Pending::default();
        let mut buffer = String::new();
        let mut decoder = Utf8Stream::default();
        let mut events = Vec::new();

        feed(
            &mut pending,
            &mut buffer,
            &mut decoder,
            b"data: \xC3",
            &mut events,
        );
        feed(
            &mut pending,
            &mut buffer,
            &mut decoder,
            b"\xA9\n\n",
            &mut events,
        );

        assert_eq!(events[0].data, "é");
    }

    #[test]
    fn batas_ukuran_dilanggar() {
        assert!(guard_bytes(11, 10).is_err());
        assert!(guard_bytes(10, 10).is_ok());
    }
}

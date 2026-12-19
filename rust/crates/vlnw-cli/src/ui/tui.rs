// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! TUI layar penuh: header, sidebar kiri, kolom chat berbingkai, kotak input
//! dengan menu slash, dan bar status.
//!
//! Hanya dibuat saat stdin dan stdout TTY. Saat aktif, [`Tui::new`] memasang
//! sink di [`crate::output`] sehingga output perintah lokal masuk ke transkrip
//! chat. Saat tidak aktif (pipa), modul ini tidak menyentuh stdout dan output
//! tetap polos tanpa escape sequence.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::agent::types::{NoticeLevel, ToolResult};
use crate::terminal::sanitize;
use crate::theme::{Color, Theme};
use crate::ui::activity::ACTIVITY_FRAMES;
use crate::ui::chat::{
    fit_width, truncate_width, visible_width, wrap_plain, ChatKind, ChatMessage,
};
use crate::ui::slash_menu::MenuEntry;

/// Informasi konteks yang digambar di header dan sidebar.
#[derive(Debug, Clone, Default)]
pub struct TuiContext {
    pub brand: String,
    pub status: String,
    pub workspace: String,
    pub sidebar_lines: Vec<String>,
}

/// Lebar sidebar kiri untuk lebar terminal tertentu (0 = tanpa sidebar).
pub fn sidebar_width(total_width: usize) -> usize {
    if total_width >= 84 {
        (total_width / 4).clamp(22, 30)
    } else if total_width >= 72 {
        22
    } else {
        0
    }
}

/// Jumlah baris tampilan menu slash (maks 8 entri + baris "… n lain").
pub fn menu_rows(entries: &[MenuEntry]) -> usize {
    if entries.is_empty() {
        0
    } else {
        entries.len().min(8) + usize::from(entries.len() > 8)
    }
}

struct TuiInner {
    theme: Theme,
    width: usize,
    height: usize,
    context: TuiContext,
    messages: Vec<ChatMessage>,
    output_block: Option<usize>,
    output_break: bool,
    stream_index: Option<usize>,
    scroll: usize,
    max_scroll: usize,
    page_rows: usize,
    follow_bottom: bool,
    editing: bool,
    prompt: String,
    input: String,
    menu: Vec<MenuEntry>,
    working: Option<String>,
    working_frame: usize,
    closed: bool,
}

impl TuiInner {
    fn new(theme: Theme, context: TuiContext, width: usize, height: usize) -> Self {
        Self {
            theme,
            width: width.max(1),
            height: height.max(1),
            context,
            messages: Vec::new(),
            output_block: None,
            output_break: false,
            stream_index: None,
            scroll: 0,
            max_scroll: 0,
            page_rows: 1,
            follow_bottom: true,
            editing: false,
            prompt: "velanawa › ".to_string(),
            input: String::new(),
            menu: Vec::new(),
            working: None,
            working_frame: 0,
            closed: false,
        }
    }

    fn stick_bottom(&mut self) {
        self.follow_bottom = true;
        self.scroll = 0;
    }

    fn push_output(&mut self, kind: ChatKind, text: &str) {
        if text.is_empty() {
            if let Some(index) = self.output_block {
                if !self.output_break {
                    if let Some(message) = self.messages.get_mut(index) {
                        message.body.push('\n');
                    }
                    self.stick_bottom();
                }
            }
            return;
        }

        if !self.output_break {
            if let Some(index) = self.output_block {
                if let Some(message) = self.messages.get_mut(index) {
                    if message.kind == kind && message.call_id.is_none() && message.title.is_none()
                    {
                        if !message.body.is_empty() {
                            message.body.push('\n');
                        }
                        message.body.push_str(text);
                        self.stick_bottom();
                        return;
                    }
                }
            }
        }

        let mut message = ChatMessage::new(kind, None, text);
        message.call_id = None;
        self.messages.push(message);
        self.output_block = Some(self.messages.len() - 1);
        self.output_break = false;
        self.stream_index = None;
        self.stick_bottom();
    }

    fn finish_output(&mut self) {
        self.output_break = true;
        self.output_block = None;
    }

    fn push_message(&mut self, message: ChatMessage) {
        self.output_break = true;
        self.output_block = None;
        self.messages.push(message);
    }

    fn push_user(&mut self, text: &str) {
        self.finish_output();
        let mut message = ChatMessage::new(ChatKind::User, Some("kamu"), text);
        message.call_id = None;
        self.push_message(message);
        self.stream_index = None;
        self.stick_bottom();
    }

    fn assistant_delta(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(index) = self.stream_index {
            if let Some(message) = self.messages.get_mut(index) {
                if message.streaming && message.kind == ChatKind::Assistant {
                    message.body.push_str(text);
                    return;
                }
            }
        }
        self.finish_output();
        let mut message = ChatMessage::new(ChatKind::Assistant, None, text);
        message.streaming = true;
        self.messages.push(message);
        self.stream_index = Some(self.messages.len() - 1);
    }

    fn finish_assistant(&mut self) {
        if let Some(index) = self.stream_index.take() {
            if let Some(message) = self.messages.get_mut(index) {
                message.streaming = false;
            }
        }
    }

    fn tool_start(&mut self, id: &str, name: &str) {
        self.finish_assistant();
        self.finish_output();
        let mut message = ChatMessage::new(ChatKind::Tool, Some(name), "");
        message.pending = true;
        message.call_id = Some(id.to_string());
        self.messages.push(message);
    }

    fn tool_result(&mut self, result: &ToolResult) {
        self.finish_assistant();
        let (kind, title, body) = if result.ok {
            let show_output = [
                "create_file",
                "edit_file",
                "apply_patch",
                "run_shell",
                "final_report",
            ]
            .contains(&result.name.as_str());
            (
                ChatKind::Tool,
                format!("{} · {} ms", sanitize(&result.name), result.duration_ms),
                if show_output {
                    result.output.clone()
                } else {
                    String::new()
                },
            )
        } else {
            let code = result
                .error
                .as_ref()
                .and_then(|error| error.detail_code.clone())
                .or_else(|| {
                    result
                        .error
                        .as_ref()
                        .map(|error| error.code.as_str().to_string())
                })
                .unwrap_or_else(|| "tool_failed".to_string());
            let body = if !result.output.trim().is_empty() {
                result.output.clone()
            } else {
                result
                    .error
                    .as_ref()
                    .map(|error| error.message.clone())
                    .unwrap_or_default()
            };
            (
                ChatKind::ToolError,
                format!("{} · {}", sanitize(&result.name), sanitize(&code)),
                body,
            )
        };

        if let Some(message) = self
            .messages
            .iter_mut()
            .find(|message| message.call_id.as_deref() == Some(result.call_id.as_str()))
        {
            message.kind = kind;
            message.title = Some(title);
            message.body = body;
            message.pending = false;
            message.call_id = None;
            return;
        }

        let mut message = ChatMessage::new(kind, Some(&title), body);
        message.call_id = None;
        self.finish_output();
        self.push_message(message);
    }

    fn tool_chunk(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        // Aliran output command ditempel ke tool yang masih berjalan; hasil
        // lengkap dari ToolResult akan menggantikan isi ini.
        if let Some(message) = self
            .messages
            .iter_mut()
            .rev()
            .find(|message| message.kind == ChatKind::Tool && message.pending)
        {
            message.body.push_str(chunk);
            self.stick_bottom();
        }
    }

    fn push_notice(&mut self, level: NoticeLevel, message: &str) {
        let label = match level {
            NoticeLevel::Warning => "warning",
            NoticeLevel::Info => "info",
        };
        let mut entry = ChatMessage::new(ChatKind::Notice, Some(label), message);
        entry.call_id = None;
        self.finish_output();
        self.push_message(entry);
    }

    fn push_error(&mut self, text: &str) {
        let mut entry = ChatMessage::new(ChatKind::Error, None, text);
        entry.call_id = None;
        self.finish_output();
        self.push_message(entry);
    }

    fn push_meta(&mut self, text: &str, warning: bool) {
        let entry = if warning {
            ChatMessage::new(ChatKind::Notice, None, text)
        } else {
            ChatMessage::new(ChatKind::Meta, None, text)
        };
        self.finish_output();
        self.push_message(entry);
    }

    fn push_raw_stream(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.assistant_delta(text);
    }

    fn clear(&mut self) {
        self.messages.clear();
        self.output_block = None;
        self.output_break = false;
        self.stream_index = None;
        self.scroll = 0;
        self.max_scroll = 0;
        self.follow_bottom = true;
    }

    fn scroll_by(&mut self, lines_up: isize) {
        if lines_up >= 0 {
            let amount = lines_up as usize;
            if amount == 0 {
                return;
            }
            self.follow_bottom = false;
            self.scroll = (self.scroll + amount).min(self.max_scroll);
        } else {
            let amount = (-lines_up) as usize;
            self.scroll = self.scroll.saturating_sub(amount);
            if self.scroll == 0 {
                self.follow_bottom = true;
            }
        }
    }

    fn scroll_page(&mut self, pages_up: isize) {
        let step = self.page_rows.max(1) as isize;
        self.scroll_by(pages_up.saturating_mul(step));
    }

    fn scroll_to_top(&mut self) {
        self.follow_bottom = false;
        self.scroll = self.max_scroll;
    }

    fn scroll_to_bottom(&mut self) {
        self.follow_bottom = true;
        self.scroll = 0;
    }

    fn render_now(&mut self) {
        if self.closed {
            return;
        }
        let frame = render_frame(self);
        let mut out = String::new();
        out.push_str("\u{1b}[?25l\u{1b}[H");
        for (index, line) in frame.lines.iter().enumerate() {
            if index > 0 {
                out.push_str("\r\n");
            }
            out.push_str("\u{1b}[0m");
            out.push_str(line);
            out.push_str("\u{1b}[0m\u{1b}[K");
        }
        out.push_str("\u{1b}[J");
        if let Some((row, column)) = frame.cursor {
            out.push_str(&format!("\u{1b}[{row};{column}H\u{1b}[?25h"));
        }
        let stdout = std::io::stdout();
        let mut lock = stdout.lock();
        let _ = lock.write_all(out.as_bytes());
        let _ = lock.flush();
    }
}

/// Pegangan bersama untuk input, event agent, dan konteks dari sesi.
#[derive(Clone)]
pub struct TuiHandle {
    inner: Arc<Mutex<TuiInner>>,
    stop: Arc<AtomicBool>,
}

impl TuiHandle {
    fn with<R>(&self, update: impl FnOnce(&mut TuiInner) -> R) -> Option<R> {
        let mut guard = self.inner.lock().ok()?;
        if guard.closed {
            return None;
        }
        let result = update(&mut guard);
        guard.render_now();
        Some(result)
    }

    pub fn update_context(&self, context: TuiContext) {
        self.with(|inner| inner.context = context);
    }

    pub fn width(&self) -> usize {
        self.inner.lock().map(|inner| inner.width).unwrap_or(80)
    }

    pub fn push_user(&self, text: &str) {
        self.with(|inner| inner.push_user(text));
    }

    pub fn assistant_delta(&self, text: &str) {
        self.with(|inner| inner.assistant_delta(text));
    }

    pub fn finish_assistant(&self) {
        self.with(TuiInner::finish_assistant);
    }

    pub fn tool_start(&self, id: &str, name: &str) {
        self.with(|inner| inner.tool_start(id, name));
    }

    pub fn tool_result(&self, result: &ToolResult) {
        self.with(|inner| inner.tool_result(result));
    }

    /// Menempelkan potongan output command ke tool yang sedang berjalan.
    pub fn tool_chunk(&self, chunk: &str) {
        self.with(|inner| inner.tool_chunk(chunk));
    }

    pub fn notice(&self, level: NoticeLevel, message: &str) {
        self.with(|inner| inner.push_notice(level, message));
    }

    pub fn push_error(&self, text: &str) {
        self.with(|inner| inner.push_error(text));
    }

    pub fn push_meta(&self, text: &str, warning: bool) {
        self.with(|inner| inner.push_meta(text, warning));
    }

    pub fn finish_output(&self) {
        self.with(TuiInner::finish_output);
    }

    pub fn clear(&self) {
        self.with(TuiInner::clear);
    }

    pub fn set_working(&self, label: Option<String>) {
        self.with(|inner| inner.working = label);
    }

    pub fn resize(&self, columns: u16, rows: u16) {
        self.with(|inner| {
            inner.width = (columns as usize).max(1);
            inner.height = (rows as usize).max(1);
            let max_scroll = inner.max_scroll;
            if inner.scroll > max_scroll {
                inner.scroll = max_scroll;
            }
        });
    }

    pub fn begin_input(&self, prompt: &str, buffer: &str, menu: Vec<MenuEntry>) {
        self.with(|inner| {
            inner.editing = true;
            inner.prompt = prompt.to_string();
            inner.input = buffer.to_string();
            inner.menu = menu;
        });
    }

    pub fn update_input(&self, prompt: &str, buffer: &str, menu: Vec<MenuEntry>) {
        self.with(|inner| {
            inner.editing = true;
            inner.prompt = prompt.to_string();
            inner.input = buffer.to_string();
            inner.menu = menu;
        });
    }

    pub fn end_input(&self) {
        self.with(|inner| {
            inner.editing = false;
            inner.input.clear();
            inner.menu.clear();
        });
    }

    pub fn scroll_by(&self, lines_up: isize) {
        self.with(|inner| inner.scroll_by(lines_up));
    }

    pub fn scroll_page(&self, pages_up: isize) {
        self.with(|inner| inner.scroll_page(pages_up));
    }

    pub fn scroll_to_top(&self) {
        self.with(TuiInner::scroll_to_top);
    }

    pub fn scroll_to_bottom(&self) {
        self.with(TuiInner::scroll_to_bottom);
    }

    /// Menonaktifkan TUI: menghentikan animasi, melepas sink output, dan
    /// mematikan raw mode supaya pesan penutup tercetak di layar normal.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(mut inner) = self.inner.lock() {
            inner.closed = true;
        }
        crate::output::set_sink(None);
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

/// TUI aktif; pemilik tunggal sumber daya layar penuh.
pub struct Tui {
    inner: Arc<Mutex<TuiInner>>,
    handle: TuiHandle,
}

impl Tui {
    pub fn new(theme: Theme, context: TuiContext, fallback_columns: usize) -> Self {
        let (width, height) = crossterm::terminal::size()
            .map(|(columns, rows)| (columns as usize, rows as usize))
            .unwrap_or((fallback_columns.max(40), 24));
        let inner = Arc::new(Mutex::new(TuiInner::new(theme, context, width, height)));
        let stop = Arc::new(AtomicBool::new(false));

        {
            let inner = Arc::clone(&inner);
            let sink: crate::output::OutputSink = Arc::new(move |kind, text| {
                let mut guard = match inner.lock() {
                    Ok(guard) => guard,
                    Err(_) => return,
                };
                if guard.closed {
                    return;
                }
                match kind {
                    crate::output::OutputKind::Line => guard.push_output(ChatKind::Info, text),
                    crate::output::OutputKind::Error => guard.push_output(ChatKind::Error, text),
                    crate::output::OutputKind::Raw => guard.push_raw_stream(text),
                }
                guard.render_now();
            });
            crate::output::set_sink(Some(sink));
        }

        {
            let inner = Arc::clone(&inner);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || loop {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(120));
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let mut guard = match inner.lock() {
                    Ok(guard) => guard,
                    Err(_) => break,
                };
                if guard.closed {
                    break;
                }
                if guard.working.is_some() {
                    guard.working_frame = guard.working_frame.wrapping_add(1);
                    guard.render_now();
                }
            });
        }

        let handle = TuiHandle {
            inner: Arc::clone(&inner),
            stop,
        };
        Self { inner, handle }
    }

    pub fn handle(&self) -> TuiHandle {
        self.handle.clone()
    }

    pub fn width(&self) -> usize {
        self.inner.lock().map(|inner| inner.width).unwrap_or(80)
    }

    pub fn shutdown(&mut self) {
        self.handle.shutdown();
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        self.handle.shutdown();
    }
}

struct Frame {
    lines: Vec<String>,
    cursor: Option<(usize, usize)>,
}

fn styled(theme: Theme, color: Option<Color>, bold: bool, text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let painted = match color {
        Some(color) => theme.paint(color, text),
        None => text.to_string(),
    };
    if bold {
        theme.bold(&painted)
    } else {
        painted
    }
}

fn render_frame(inner: &mut TuiInner) -> Frame {
    let theme = inner.theme;
    let width = inner.width.max(1);
    let height = inner.height.max(1);

    if width < 64 || height < 12 {
        return render_compact(inner);
    }

    let header = render_header(inner, width);
    let footer = render_footer(inner, width);
    let body_rows = height.saturating_sub(2);
    let sidebar_w = sidebar_width(width);
    let main_x = if sidebar_w > 0 { sidebar_w + 1 } else { 0 };
    let main_w = width.saturating_sub(main_x).max(8);

    let wanted_menu = if inner.editing {
        menu_rows(&inner.menu)
    } else {
        0
    };
    let max_menu = body_rows.saturating_sub(7);
    let visible_menu_rows = wanted_menu.min(max_menu);
    let input_h = 3 + visible_menu_rows;
    let chat_h = body_rows.saturating_sub(input_h).max(3);

    let content_w = main_w.saturating_sub(4).max(1);
    let transcript = render_transcript(inner, content_w);
    let visible_content_rows = chat_h.saturating_sub(2).max(1);
    let total_lines = transcript.len();
    let max_scroll = total_lines.saturating_sub(visible_content_rows);
    inner.max_scroll = max_scroll;
    inner.page_rows = visible_content_rows;

    let effective_scroll = if inner.follow_bottom {
        0
    } else {
        inner.scroll.min(max_scroll)
    };
    if !inner.follow_bottom && inner.scroll > max_scroll {
        inner.scroll = max_scroll;
    }
    let start = max_scroll.saturating_sub(effective_scroll);

    let mut main_rows: Vec<String> = Vec::with_capacity(body_rows);
    let scroll_note = if effective_scroll > 0 {
        format!(" · gulir +{effective_scroll} baris")
    } else {
        String::new()
    };
    let chat_title = format!("Chat{scroll_note}");

    main_rows.push(border_top(theme, &chat_title, main_w));

    for row in 0..visible_content_rows {
        let line = transcript
            .get(start + row)
            .map(String::as_str)
            .unwrap_or("");
        let fitted = fit_width(line, content_w);
        let bar = styled(theme, Some(Color::Primary), false, "│");
        main_rows.push(format!("{bar} {fitted} {bar}"));
    }

    if chat_h >= 3 {
        main_rows.push(border_bottom(theme, main_w));
    } else if chat_h == 2 {
        // Tanpa border bawah bila ruang sangat sempit.
    }

    let input_title = if inner.prompt.contains("jawab") {
        "Jawab"
    } else {
        "Input"
    };
    main_rows.push(border_top(theme, input_title, main_w));

    let prompt = sanitize(&inner.prompt);
    let prompt_w = visible_width(&prompt);
    let input_clean: String = sanitize(&inner.input).replace(['\r', '\n'], " ");
    let buffer_w = visible_width(&input_clean);
    let max_buffer_w = content_w.saturating_sub(prompt_w);
    let shown_buffer = if buffer_w > max_buffer_w {
        if max_buffer_w == 0 {
            String::new()
        } else {
            tail_to_width(&input_clean, max_buffer_w.saturating_sub(1))
        }
    } else {
        input_clean.clone()
    };
    let shown_w = visible_width(&shown_buffer);
    let input_text = format!(
        "{}{}",
        styled(theme, Some(Color::Primary), true, &prompt),
        styled(theme, Some(Color::Text), false, &shown_buffer)
    );
    let fitted_input = fit_width(&input_text, content_w);

    let mut cursor = None;
    if inner.editing {
        let input_row = 2 + chat_h + 1;
        let input_col = main_x + 3 + prompt_w + shown_w;
        cursor = Some((input_row, input_col.min(width.max(1))));
    }

    let bar = styled(theme, Some(Color::Primary), false, "│");
    main_rows.push(format!("{bar} {fitted_input} {bar}"));

    render_menu_rows(
        theme,
        &inner.menu,
        visible_menu_rows,
        content_w,
        main_w,
        &mut main_rows,
    );

    main_rows.push(border_bottom(theme, main_w));

    let mut rows: Vec<String> = Vec::with_capacity(height);
    rows.push(header);
    for row_index in 0..body_rows {
        let main = main_rows
            .get(row_index)
            .cloned()
            .unwrap_or_else(|| " ".repeat(main_w));
        if sidebar_w > 0 {
            let side_plain = inner
                .context
                .sidebar_lines
                .get(row_index)
                .map(String::as_str)
                .unwrap_or("");
            let side = style_sidebar_line(theme, row_index, side_plain, sidebar_w);
            let separator = styled(theme, Some(Color::Muted), false, "│");
            rows.push(format!("{side}{separator}{main}"));
        } else {
            rows.push(main);
        }
    }
    rows.push(footer);

    Frame {
        lines: rows,
        cursor,
    }
}

fn render_compact(inner: &mut TuiInner) -> Frame {
    let theme = inner.theme;
    let width = inner.width.max(1);
    let height = inner.height.max(1);
    let header = render_header(inner, width);
    let footer = render_footer(inner, width);

    let menu_total = if inner.editing {
        menu_rows(&inner.menu).min(3)
    } else {
        0
    };
    let transcript_rows = height.saturating_sub(2 + 1 + menu_total).max(1);
    let transcript = render_transcript(inner, width);
    let total_lines = transcript.len();
    let max_scroll = total_lines.saturating_sub(transcript_rows);
    inner.max_scroll = max_scroll;
    inner.page_rows = transcript_rows;
    let effective_scroll = if inner.follow_bottom {
        0
    } else {
        inner.scroll.min(max_scroll)
    };
    let start = max_scroll.saturating_sub(effective_scroll);

    let mut rows: Vec<String> = Vec::with_capacity(height);
    rows.push(header);
    for row in 0..transcript_rows {
        let line = transcript
            .get(start + row)
            .map(String::as_str)
            .unwrap_or("");
        rows.push(truncate_width(line, width));
    }

    if menu_total > 0 {
        for line in menu_display_lines(theme, &inner.menu, width) {
            if rows.len() + 1 < height {
                rows.push(line);
            }
        }
    }

    let prompt = sanitize(&inner.prompt);
    let prompt_w = visible_width(&prompt);
    let input_clean: String = sanitize(&inner.input).replace(['\r', '\n'], " ");
    let max_buffer_w = width.saturating_sub(prompt_w);
    let shown_buffer = if visible_width(&input_clean) > max_buffer_w {
        if max_buffer_w == 0 {
            String::new()
        } else {
            tail_to_width(&input_clean, max_buffer_w.saturating_sub(1))
        }
    } else {
        input_clean
    };
    let shown_w = visible_width(&shown_buffer);
    let input_line = format!(
        "{}{}",
        styled(theme, Some(Color::Primary), true, &prompt),
        styled(theme, Some(Color::Text), false, &shown_buffer)
    );
    let input_row_index = rows.len();
    rows.push(truncate_width(&input_line, width));

    let cursor = if inner.editing {
        Some((
            input_row_index + 1,
            (prompt_w + shown_w + 1).min(width.max(1)),
        ))
    } else {
        None
    };

    while rows.len() + 1 < height {
        rows.push(String::new());
    }
    rows.truncate(height.saturating_sub(1));
    rows.push(footer);
    rows.truncate(height);

    Frame {
        lines: rows,
        cursor,
    }
}

fn render_header(inner: &TuiInner, width: usize) -> String {
    let theme = inner.theme;
    let brand = sanitize(&inner.context.brand);
    let status = sanitize(&inner.context.status);
    let workspace = sanitize(&inner.context.workspace);
    let workspace_width = visible_width(&workspace);
    let left_plain = format!(" {brand} │ {status}");
    let left_w = visible_width(&left_plain);
    let right = format!(" {workspace} ");

    if left_w + workspace_width + 2 <= width {
        let left = format!(
            " {} {} {}",
            styled(theme, Some(Color::Primary), true, &brand),
            styled(theme, Some(Color::Muted), false, "│"),
            styled(theme, Some(Color::Text), false, &status)
        );
        let gap = width.saturating_sub(left_w + workspace_width + 2);
        let right_styled = styled(theme, Some(Color::Muted), false, &right);
        return format!("{left}{}{right_styled}", " ".repeat(gap));
    }

    // Ruang sempit: workspace disembunyikan, status dipotong.
    let brand_avail = width.saturating_sub(9).max(4);
    let brand_txt = truncate_width(&brand, brand_avail.min(brand.chars().count().max(1)));
    let brand_w = visible_width(&brand_txt);
    let status_avail = width.saturating_sub(1 + brand_w + 3 + 1);
    let status_txt = if status_avail > 0 {
        truncate_width(&status, status_avail)
    } else {
        String::new()
    };
    let line = if status_txt.is_empty() {
        format!(" {}", styled(theme, Some(Color::Primary), true, &brand_txt))
    } else {
        format!(
            " {} {} {} ",
            styled(theme, Some(Color::Primary), true, &brand_txt),
            styled(theme, Some(Color::Muted), false, "│"),
            styled(theme, Some(Color::Text), false, &status_txt)
        )
    };
    fit_width(&line, width)
}

fn render_footer(inner: &TuiInner, width: usize) -> String {
    let theme = inner.theme;
    let (left_plain, left_styled) = match &inner.working {
        Some(label) => {
            let frame = ACTIVITY_FRAMES[inner.working_frame % ACTIVITY_FRAMES.len()];
            let text = format!(" {frame} {}", sanitize(label));
            (
                text.clone(),
                styled(
                    theme,
                    Some(Color::Warning),
                    false,
                    &truncate_width(&text, width),
                ),
            )
        }
        None => (
            " siap".to_string(),
            styled(theme, Some(Color::Muted), false, " siap"),
        ),
    };
    let left_w = visible_width(&left_plain);
    let hint = if inner.scroll > 0 && !inner.follow_bottom {
        "PgUp/PgDn gulir · End ikuti · /help · /exit "
    } else {
        "PgUp/PgDn gulir · /help · /exit "
    };
    let hint_w = visible_width(hint);
    if left_w + hint_w < width {
        let gap = width - left_w - hint_w;
        format!(
            "{left_styled}{}{}",
            " ".repeat(gap),
            styled(theme, Some(Color::Muted), false, hint)
        )
    } else if left_w < width {
        let remaining = width - left_w;
        let visible_hint = truncate_width(hint, remaining);
        format!(
            "{left_styled}{}",
            styled(theme, Some(Color::Muted), false, &visible_hint)
        )
    } else {
        fit_width(&left_styled, width)
    }
}

fn style_sidebar_line(theme: Theme, row_index: usize, plain: &str, width: usize) -> String {
    // Line sidebar sudah dibersihkan & dipotong oleh render_sidebar; tetap
    // disaring di sini karena bisa memuat nama sesi/tugas dari disk.
    let clean = sanitize(plain);
    let divider = !clean.trim().is_empty()
        && clean
            .chars()
            .all(|character| character == '─' || character == ' ');
    let text = if divider {
        "─".repeat(width)
    } else {
        fit_width(&clean, width)
    };
    if row_index == 0 {
        styled(theme, Some(Color::Primary), true, &text)
    } else if clean.trim_start().starts_with('>') && clean.contains('◐') {
        styled(theme, Some(Color::Warning), false, &text)
    } else if clean.trim_start().starts_with('>') {
        styled(theme, Some(Color::Success), false, &text)
    } else if clean
        .chars()
        .all(|character| character == '─' || character == ' ')
    {
        styled(theme, Some(Color::Muted), false, &text)
    } else if clean.trim_start().starts_with("mode")
        || clean.trim_start().starts_with("effort")
        || clean.trim_start().starts_with("model")
    {
        styled(theme, Some(Color::Text), false, &text)
    } else {
        styled(theme, Some(Color::Muted), false, &text)
    }
}

fn border_top(theme: Theme, title: &str, width: usize) -> String {
    let width = width.max(2);
    let title_clean = sanitize(title);
    let inner_w = width - 2;
    if inner_w < 4 {
        return styled(theme, Some(Color::Primary), false, &"─".repeat(width));
    }
    let title_text = truncate_width(&title_clean, inner_w.saturating_sub(4));
    let title_w = visible_width(&title_text);
    let dashes = inner_w.saturating_sub(title_w + 3);
    let border = styled(theme, Some(Color::Primary), false, "─");
    let title_part = format!(
        " {} ",
        styled(theme, Some(Color::Primary), true, &title_text)
    );
    format!(
        "{}{}{}{}{}",
        styled(theme, Some(Color::Primary), false, "╭"),
        border,
        title_part,
        styled(theme, Some(Color::Primary), false, &"─".repeat(dashes)),
        styled(theme, Some(Color::Primary), false, "╮"),
    )
}

fn border_bottom(theme: Theme, width: usize) -> String {
    let width = width.max(2);
    let line = format!("╰{}╯", "─".repeat(width.saturating_sub(2)));
    styled(theme, Some(Color::Primary), false, &line)
}

fn render_menu_rows(
    theme: Theme,
    entries: &[MenuEntry],
    allowed_rows: usize,
    content_w: usize,
    main_w: usize,
    rows: &mut Vec<String>,
) {
    if allowed_rows == 0 {
        return;
    }
    let lines = menu_display_lines_limited(theme, entries, content_w, allowed_rows);
    for line in lines {
        let fitted = fit_width(&line, content_w);
        let bar = styled(theme, Some(Color::Primary), false, "│");
        rows.push(format!("{bar} {fitted} {bar}"));
    }
    let _ = main_w;
}

fn menu_display_lines(theme: Theme, entries: &[MenuEntry], width: usize) -> Vec<String> {
    menu_display_lines_limited(theme, entries, width, 3)
}

fn menu_display_lines_limited(
    theme: Theme,
    entries: &[MenuEntry],
    width: usize,
    limit: usize,
) -> Vec<String> {
    if entries.is_empty() || limit == 0 {
        return Vec::new();
    }
    let max_entries = 8usize.min(limit);
    let visible = &entries[..entries.len().min(max_entries)];
    let name_w = visible
        .iter()
        .map(|entry| visible_width(&entry.name))
        .max()
        .unwrap_or(0);
    let mut lines = Vec::new();
    for entry in visible {
        let name = sanitize(&entry.name);
        let description = sanitize(&entry.description);
        let padded_name = format!("{name:<name_w$}");
        let room = width.saturating_sub(name_w + 2);
        let desc = if visible_width(&description) > room {
            truncate_width(&description, room)
        } else {
            description
        };
        let line = if theme.enabled() {
            format!(
                "{} {}",
                styled(theme, Some(Color::Primary), true, &padded_name),
                styled(theme, Some(Color::Muted), false, &desc)
            )
        } else {
            format!("{padded_name} {desc}")
        };
        lines.push(line);
    }
    if entries.len() > visible.len() && lines.len() < limit {
        let rest = entries.len() - visible.len();
        lines.push(styled(
            theme,
            Some(Color::Muted),
            false,
            &format!("… {rest} perintah lain"),
        ));
    }
    lines
}

/// Mengambil ekor teks yang muat dalam `width` kolom (dengan elipsis di depan
/// bila terpotong), untuk menjaga kursor tetap terlihat pada input panjang.
fn tail_to_width(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if visible_width(text) <= width {
        return text.to_string();
    }
    let target = width.saturating_sub(1);
    let mut kept: Vec<char> = Vec::new();
    let mut used = 0;
    for character in text.chars().rev() {
        let cw = crate::ui::chat::char_width(character).max(1);
        if used + cw > target {
            break;
        }
        kept.push(character);
        used += cw;
    }
    kept.reverse();
    let mut result = String::from("…");
    result.extend(kept);
    result
}

fn render_transcript(inner: &TuiInner, width: usize) -> Vec<String> {
    let theme = inner.theme;
    let width = width.max(1);
    let mut out: Vec<String> = Vec::new();

    for (index, message) in inner.messages.iter().enumerate() {
        let block = render_message(theme, message, width);
        if block.is_empty() {
            continue;
        }
        if index > 0 && !out.is_empty() {
            out.push(String::new());
        }
        out.extend(block);
    }

    if out.is_empty() {
        out.push(styled(
            theme,
            Some(Color::Muted),
            false,
            &truncate_width("Belum ada percakapan. Ketik pesan atau /help.", width),
        ));
    }
    out
}

fn push_body(block: &mut Vec<String>, theme: Theme, color: Color, body: &str, width: usize) {
    let clean = sanitize(body);
    let trimmed = clean.trim_end_matches('\n');
    if trimmed.trim().is_empty() {
        return;
    }
    // Blok kode berpagar ``` diberi gutter dan warna redup supaya tidak
    // bercampur dengan prosa; tetap di-wrap karena terminal tidak bisa
    // menggulir horizontal di dalam kolom chat.
    let mut in_code = false;
    for raw in trimmed.split('\n') {
        if raw.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            for line in wrap_plain(raw, width.saturating_sub(2).max(1)) {
                block.push(styled(
                    theme,
                    Some(Color::Muted),
                    false,
                    &format!("▏{line}"),
                ));
            }
        } else {
            for line in wrap_plain(raw, width) {
                block.push(styled(theme, Some(color), false, &line));
            }
        }
    }
}

fn render_message(theme: Theme, message: &ChatMessage, width: usize) -> Vec<String> {
    let mut block: Vec<String> = Vec::new();
    let title = message.title.as_deref().map(sanitize);
    match message.kind {
        ChatKind::User => {
            let heading = format!("› {}", title.as_deref().unwrap_or("kamu"));
            block.push(styled(
                theme,
                Some(Color::Primary),
                true,
                &truncate_width(&heading, width),
            ));
            push_body(&mut block, theme, Color::Text, &message.body, width);
        }
        ChatKind::Assistant => {
            let mut heading = "✦ Velanawa".to_string();
            if message.streaming {
                heading.push_str(" · menulis…");
            }
            block.push(styled(
                theme,
                Some(Color::Primary),
                true,
                &truncate_width(&heading, width),
            ));
            push_body(&mut block, theme, Color::Text, &message.body, width);
            if message.streaming {
                block.push(styled(theme, Some(Color::Primary), false, "▍"));
            }
        }
        ChatKind::Tool => {
            let name = title.as_deref().unwrap_or("tool");
            let heading = if message.pending {
                format!("⚒ {name} · berjalan…")
            } else {
                format!("✓ {name}")
            };
            let color = if message.pending {
                Color::Warning
            } else {
                Color::Success
            };
            block.push(styled(
                theme,
                Some(color),
                false,
                &truncate_width(&heading, width),
            ));
            push_body(&mut block, theme, Color::Text, &message.body, width);
        }
        ChatKind::ToolError => {
            let name = title.as_deref().unwrap_or("tool");
            let heading = format!("✗ {name}");
            block.push(styled(
                theme,
                Some(Color::Error),
                true,
                &truncate_width(&heading, width),
            ));
            push_body(&mut block, theme, Color::Warning, &message.body, width);
        }
        ChatKind::Notice => match title {
            Some(label) if !label.trim().is_empty() => {
                let heading = format!("! {label}");
                block.push(styled(
                    theme,
                    Some(Color::Warning),
                    true,
                    &truncate_width(&heading, width),
                ));
                push_body(&mut block, theme, Color::Warning, &message.body, width);
            }
            _ => {
                let clean = sanitize(&message.body);
                let trimmed = clean.trim_end_matches('\n');
                if !trimmed.trim().is_empty() {
                    for (line_index, line) in wrap_plain(trimmed, width.saturating_sub(2).max(1))
                        .into_iter()
                        .enumerate()
                    {
                        let prefix = if line_index == 0 { "! " } else { "  " };
                        block.push(styled(
                            theme,
                            Some(Color::Warning),
                            false,
                            &format!("{prefix}{line}"),
                        ));
                    }
                }
            }
        },
        ChatKind::Error => {
            let clean = sanitize(&message.body);
            let trimmed = clean.trim_end_matches('\n');
            if !trimmed.trim().is_empty() {
                for (line_index, line) in wrap_plain(trimmed, width.saturating_sub(2).max(1))
                    .into_iter()
                    .enumerate()
                {
                    let prefix = if line_index == 0 { "✗ " } else { "  " };
                    block.push(styled(
                        theme,
                        Some(Color::Error),
                        false,
                        &format!("{prefix}{line}"),
                    ));
                }
            }
        }
        ChatKind::Meta => {
            let clean = sanitize(&message.body);
            let trimmed = clean.trim_end_matches('\n');
            for line in wrap_plain(trimmed, width) {
                block.push(styled(theme, Some(Color::Muted), false, &line));
            }
        }
        ChatKind::Info => {
            push_body(&mut block, theme, Color::Text, &message.body, width);
        }
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::{ToolErrorInfo, ToolFailureCode};

    fn test_inner(width: usize, height: usize) -> TuiInner {
        TuiInner::new(
            Theme::new(false),
            TuiContext {
                brand: "Velanawa 1.7.0".to_string(),
                status: "build · effort medium · lokal/m1".to_string(),
                workspace: "C:\\proyek\\demo".to_string(),
                sidebar_lines: vec![
                    "[sesi]  agent".to_string(),
                    "──────────────────".to_string(),
                    "mode    build".to_string(),
                    "> ses-1".to_string(),
                ],
            },
            width,
            height,
        )
    }

    #[test]
    fn frame_penuh_memuat_header_sidebar_chat_dan_input() {
        let mut inner = test_inner(100, 24);
        inner.push_user("halo");
        inner.assistant_delta("Hai! Saya siap membantu.");
        inner.finish_assistant();
        inner.editing = true;
        let frame = render_frame(&mut inner);
        assert_eq!(frame.lines.len(), 24);
        for line in &frame.lines {
            assert!(visible_width(line) <= 100, "terlalu lebar: {line:?}");
        }
        let joined = frame.lines.join("\n");
        assert!(joined.contains("Velanawa 1.7.0"));
        assert!(joined.contains("lokal/m1"));
        assert!(joined.contains("[sesi]  agent"));
        assert!(joined.contains("╭─ Chat"));
        assert!(joined.contains("› kamu"));
        assert!(joined.contains("✦ Velanawa"));
        assert!(joined.contains("Hai! Saya siap"));
        assert!(joined.contains("╭─ Input"));
        assert!(joined.contains("velanawa ›"));
        assert!(frame.cursor.is_some());
    }

    #[test]
    fn sidebar_sembunyi_di_terminal_sempit() {
        let mut inner = test_inner(70, 24);
        let frame = render_frame(&mut inner);
        let joined = frame.lines.join("\n");
        assert!(!joined.contains("[sesi]  agent"));
        assert!(joined.contains("╭─ Chat"));
        assert_eq!(sidebar_width(70), 0);
        assert_eq!(sidebar_width(120), 30);
    }

    #[test]
    fn menu_slash_digambar_dalam_kotak_input() {
        let mut inner = test_inner(100, 24);
        inner.editing = true;
        inner.input = "/he".to_string();
        inner.menu = vec![MenuEntry {
            name: "/help".to_string(),
            description: "tampilkan bantuan ini".to_string(),
        }];
        let frame = render_frame(&mut inner);
        let joined = frame.lines.join("\n");
        assert!(joined.contains("/help"));
        assert!(joined.contains("tampilkan bantuan"));
    }

    #[test]
    fn tool_error_menampilkan_kode_dan_pesan() {
        let mut inner = test_inner(100, 24);
        inner.tool_start("c1", "read_file");
        inner.tool_result(&ToolResult {
            call_id: "c1".to_string(),
            name: "read_file".to_string(),
            ok: false,
            output: "Path \"a.txt\" tidak ditemukan.".to_string(),
            duration_ms: 2,
            truncated: false,
            error: Some(ToolErrorInfo {
                code: ToolFailureCode::ToolFailed,
                detail_code: Some("ERR_PATH_NOT_FOUND".to_string()),
                message: "Path \"a.txt\" tidak ditemukan.".to_string(),
            }),
        });
        let frame = render_frame(&mut inner);
        let joined = frame.lines.join("\n");
        assert!(joined.contains("✗ read_file · ERR_PATH_NOT_FOUND"));
        assert!(joined.contains("tidak ditemukan"));
    }

    #[test]
    fn scroll_menahan_baris_lama_dan_kembali_ke_bawah() {
        let mut inner = test_inner(100, 14);
        for index in 0..12 {
            inner.push_output(ChatKind::Info, &format!("baris-{index}"));
        }
        let bottom = render_frame(&mut inner);
        let bottom_joined = bottom.lines.join("\n");
        assert!(bottom_joined.contains("baris-11"));
        assert!(!bottom_joined.contains("baris-0"));

        inner.scroll_page(1);
        let scrolled = render_frame(&mut inner);
        assert!(!scrolled.lines.join("\n").contains("baris-11"));
        assert!(scrolled.lines.join("\n").contains("baris-0"));

        inner.scroll_to_bottom();
        let again = render_frame(&mut inner);
        assert!(again.lines.join("\n").contains("baris-11"));
    }

    #[test]
    fn blok_kode_diberi_gutter_dan_penanda_pagar_dibuang() {
        let mut inner = test_inner(100, 30);
        inner.push_user("buat fn");
        inner.assistant_delta("Contoh:\n```rust\nfn main() {}\n```\nSelesai.");
        inner.finish_assistant();
        let frame = render_frame(&mut inner);
        let joined = frame.lines.join("\n");
        assert!(joined.contains("▏fn main() {}"));
        assert!(!joined.contains("```"));
        assert!(joined.contains("Selesai."));
    }

    #[test]
    fn output_beruntun_digabung_dan_dipisah_setelah_finish() {
        let mut inner = test_inner(100, 24);
        inner.push_output(ChatKind::Info, "baris satu");
        inner.push_output(ChatKind::Info, "baris dua");
        assert_eq!(inner.messages.len(), 1);
        assert_eq!(inner.messages[0].body, "baris satu\nbaris dua");
        inner.finish_output();
        inner.push_output(ChatKind::Info, "blok baru");
        assert_eq!(inner.messages.len(), 2);
    }

    #[test]
    fn input_panjang_menampilkan_ekor_dan_kursor_di_dalam_layar() {
        let mut inner = test_inner(80, 24);
        inner.editing = true;
        inner.input = "x".repeat(200);
        let frame = render_frame(&mut inner);
        let (row, column) = frame.cursor.expect("kursor input");
        assert!((1..=24).contains(&row));
        assert!(column <= 80);
        assert!(frame.lines[row - 1].contains('…'));
    }

    #[test]
    fn mode_kompak_tetap_menghasilkan_baris_pas() {
        let mut inner = test_inner(50, 10);
        inner.push_output(ChatKind::Info, "halo");
        let frame = render_frame(&mut inner);
        assert_eq!(frame.lines.len(), 10);
        for line in &frame.lines {
            assert!(visible_width(line) <= 50, "terlalu lebar: {line:?}");
        }
    }
}

// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Unified diff line-based yang dibatasi.
//!
//! Paritas dengan `src/tools/diff.ts`: LCS dengan batas sel agar file besar
//! tidak menghabiskan memori; bila batas terlampaui, diff disederhanakan dan
//! ditandai jujur.

pub const DEFAULT_CONTEXT_LINES: usize = 3;
pub const DEFAULT_MAX_CELLS: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpType {
    Equal,
    Delete,
    Insert,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Op {
    pub kind: OpType,
    pub line: String,
}

#[derive(Debug, Clone, Default)]
pub struct DiffOptions {
    pub context_lines: Option<usize>,
    pub max_cells: Option<usize>,
    /// Tandai file baru sehingga header memakai `/dev/null`.
    pub new_file: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffResult {
    pub text: String,
    pub added: usize,
    pub removed: usize,
    /// `true` bila diff tidak presisi karena perubahan terlalu besar.
    pub simplified: bool,
}

fn split_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();

    if lines.last() == Some(&"") {
        lines.pop();
    }

    lines
}

fn count_type(ops: &[Op], kind: OpType) -> usize {
    ops.iter().filter(|op| op.kind == kind).count()
}

fn compute_ops(a: &[&str], b: &[&str], max_cells: usize) -> (Vec<Op>, bool) {
    let mut start = 0;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }

    let mut end_a = a.len();
    let mut end_b = b.len();
    while end_a > start && end_b > start && a[end_a - 1] == b[end_b - 1] {
        end_a -= 1;
        end_b -= 1;
    }

    let middle_a = &a[start..end_a];
    let middle_b = &b[start..end_b];

    let mut ops: Vec<Op> = a[..start]
        .iter()
        .map(|line| Op {
            kind: OpType::Equal,
            line: (*line).to_string(),
        })
        .collect();

    let suffix: Vec<Op> = a[end_a..]
        .iter()
        .map(|line| Op {
            kind: OpType::Equal,
            line: (*line).to_string(),
        })
        .collect();

    if middle_a.is_empty() && middle_b.is_empty() {
        ops.extend(suffix);
        return (ops, false);
    }

    let rows = middle_a.len();
    let columns = middle_b.len();

    if (rows + 1).saturating_mul(columns + 1) > max_cells {
        ops.extend(middle_a.iter().map(|line| Op {
            kind: OpType::Delete,
            line: (*line).to_string(),
        }));
        ops.extend(middle_b.iter().map(|line| Op {
            kind: OpType::Insert,
            line: (*line).to_string(),
        }));
        ops.extend(suffix);
        return (ops, true);
    }

    let width = columns + 1;
    let mut table = vec![0u32; (rows + 1) * width];

    for row in (0..rows).rev() {
        for column in (0..columns).rev() {
            table[row * width + column] = if middle_a[row] == middle_b[column] {
                table[(row + 1) * width + column + 1] + 1
            } else {
                table[(row + 1) * width + column].max(table[row * width + column + 1])
            };
        }
    }

    let mut row = 0;
    let mut column = 0;

    while row < rows && column < columns {
        if middle_a[row] == middle_b[column] {
            ops.push(Op {
                kind: OpType::Equal,
                line: middle_a[row].to_string(),
            });
            row += 1;
            column += 1;
            continue;
        }

        let down = table[(row + 1) * width + column];
        let right = table[row * width + column + 1];

        if down >= right {
            ops.push(Op {
                kind: OpType::Delete,
                line: middle_a[row].to_string(),
            });
            row += 1;
        } else {
            ops.push(Op {
                kind: OpType::Insert,
                line: middle_b[column].to_string(),
            });
            column += 1;
        }
    }

    while row < rows {
        ops.push(Op {
            kind: OpType::Delete,
            line: middle_a[row].to_string(),
        });
        row += 1;
    }

    while column < columns {
        ops.push(Op {
            kind: OpType::Insert,
            line: middle_b[column].to_string(),
        });
        column += 1;
    }

    ops.extend(suffix);
    (ops, false)
}

fn build_hunks(ops: &[Op], context_lines: usize) -> Vec<String> {
    let mut changes: Vec<usize> = Vec::new();
    for (index, op) in ops.iter().enumerate() {
        if op.kind != OpType::Equal {
            changes.push(index);
        }
    }

    if changes.is_empty() {
        return Vec::new();
    }

    let mut old_before: Vec<usize> = Vec::with_capacity(ops.len());
    let mut new_before: Vec<usize> = Vec::with_capacity(ops.len());
    let mut old_count = 0;
    let mut new_count = 0;

    for op in ops {
        old_before.push(old_count);
        new_before.push(new_count);

        if op.kind != OpType::Insert {
            old_count += 1;
        }

        if op.kind != OpType::Delete {
            new_count += 1;
        }
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();

    for &index in &changes {
        let start = index.saturating_sub(context_lines);
        let end = (index + context_lines + 1).min(ops.len());

        match ranges.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => ranges.push((start, end)),
        }
    }

    let mut output: Vec<String> = Vec::new();

    for (start, end) in ranges {
        let slice = &ops[start..end];
        let removed = count_type(slice, OpType::Delete);
        let added = count_type(slice, OpType::Insert);
        let old_start = if removed == 0 {
            old_before[start]
        } else {
            old_before[start] + 1
        };
        let new_start = if added == 0 {
            new_before[start]
        } else {
            new_before[start] + 1
        };
        let old_total = count_type(slice, OpType::Equal) + removed;
        let new_total = count_type(slice, OpType::Equal) + added;

        output.push(format!(
            "@@ -{old_start},{} +{new_start},{} @@",
            if removed == 0 { 0 } else { old_total },
            if added == 0 { 0 } else { new_total }
        ));

        for op in slice {
            let marker = match op.kind {
                OpType::Equal => ' ',
                OpType::Delete => '-',
                OpType::Insert => '+',
            };
            output.push(format!("{marker}{}", op.line));
        }
    }

    output
}

/// Membuat unified diff `a/<label>` → `b/<label>`.
pub fn create_unified_diff(
    old_text: &str,
    new_text: &str,
    label: &str,
    options: &DiffOptions,
) -> DiffResult {
    if old_text == new_text {
        return DiffResult {
            text: String::new(),
            added: 0,
            removed: 0,
            simplified: false,
        };
    }

    if old_text.replace("\r\n", "\n") == new_text.replace("\r\n", "\n") {
        return DiffResult {
            text: "# Perbedaan hanya pada line ending (CRLF/LF).\n".to_string(),
            added: 0,
            removed: 0,
            simplified: false,
        };
    }

    let old_lines = split_lines(old_text);
    let new_lines = split_lines(new_text);

    if old_lines == new_lines {
        return DiffResult {
            text: "# Perbedaan hanya pada baris baru di akhir file (newline EOF).\n".to_string(),
            added: 0,
            removed: 0,
            simplified: false,
        };
    }

    let (ops, simplified) = compute_ops(
        &old_lines,
        &new_lines,
        options.max_cells.unwrap_or(DEFAULT_MAX_CELLS).max(1),
    );
    let hunks = build_hunks(&ops, options.context_lines.unwrap_or(DEFAULT_CONTEXT_LINES));

    if hunks.is_empty() {
        return DiffResult {
            text: "# Tidak ada perbedaan baris yang terdeteksi.\n".to_string(),
            added: 0,
            removed: 0,
            simplified,
        };
    }

    let old_header = if options.new_file {
        "/dev/null".to_string()
    } else {
        format!("a/{label}")
    };

    let mut lines: Vec<String> = Vec::new();
    if simplified {
        lines.push(
            "# Diff disederhanakan: perubahan terlalu besar untuk dibandingkan presisi."
                .to_string(),
        );
    }
    lines.push(format!("--- {old_header}"));
    lines.push(format!("+++ b/{label}"));
    lines.extend(hunks);

    DiffResult {
        text: format!("{}\n", lines.join("\n")),
        added: count_type(&ops, OpType::Insert),
        removed: count_type(&ops, OpType::Delete),
        simplified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(old: &str, new: &str) -> DiffResult {
        create_unified_diff(old, new, "file.txt", &DiffOptions::default())
    }

    #[test]
    fn teks_sama_tanpa_diff() {
        let result = diff("a\n", "a\n");
        assert_eq!(result.text, "");
        assert_eq!(result.added, 0);
    }

    #[test]
    fn hanya_line_ending_ditandai() {
        let result = diff("a\r\nb\r\n", "a\nb\n");
        assert!(result.text.contains("line ending"));
    }

    #[test]
    fn perubahan_biasa_menghasilkan_hunk() {
        let result = diff("a\nb\nc\n", "a\nB\nc\n");
        assert!(result.text.contains("@@ -1,3 +1,3 @@"));
        assert!(result.text.contains("-b"));
        assert!(result.text.contains("+B"));
        assert_eq!(result.added, 1);
        assert_eq!(result.removed, 1);
        assert!(!result.simplified);
    }

    #[test]
    fn file_baru_memakai_dev_null() {
        let result = create_unified_diff(
            "",
            "baris\n",
            "baru.txt",
            &DiffOptions {
                new_file: true,
                ..Default::default()
            },
        );
        assert!(result.text.starts_with("--- /dev/null"));
        assert!(result.text.contains("+++ b/baru.txt"));
        assert_eq!(result.added, 1);
    }

    #[test]
    fn batas_sel_membuat_diff_sederhana() {
        let old = "a\nb\nc\nd\n";
        let new = "w\nx\ny\nz\n";
        let result = create_unified_diff(
            old,
            new,
            "f",
            &DiffOptions {
                max_cells: Some(1),
                ..Default::default()
            },
        );
        assert!(result.simplified);
        assert!(result.text.contains("disederhanakan"));
        assert_eq!(result.added, 4);
        assert_eq!(result.removed, 4);
    }
}

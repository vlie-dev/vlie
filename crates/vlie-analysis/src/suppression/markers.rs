// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Same-line marker parsing and Checkstyle range state (SPC-0240).

use smol_str::SmolStr;
use vlie_common::SuppressionTool;

use super::{Suppression, SuppressionSource};

/// Read line markers from actual comment tokens, never from literals or block comments.
pub(super) fn comment_marker(
    text: &str,
    comment: &str,
    offset: usize,
    checkstyle_start: &mut Option<usize>,
    out: &mut Vec<Suppression>,
) {
    let Some(body) = comment.strip_prefix("//").map(str::trim_start) else {
        return;
    };
    let start = text[..offset].rfind(['\r', '\n']).map_or(0, |i| i + 1);
    let end = text[offset..]
        .find(['\r', '\n'])
        .map_or(text.len(), |i| offset + i);
    for (marker, tool) in [
        ("NOPMD", SuppressionTool::Pmd),
        ("NOSONAR", SuppressionTool::Sonar),
        ("nosemgrep", SuppressionTool::Semgrep),
        ("skipcq", SuppressionTool::DeepSource),
        ("vlie:ignore", SuppressionTool::Vlie),
        ("CHECKSTYLE:OFF", SuppressionTool::Checkstyle),
        ("CHECKSTYLE:ON", SuppressionTool::Checkstyle),
    ] {
        let Some(rest) = body.strip_prefix(marker) else {
            continue;
        };
        if !rest.is_empty() && !rest.starts_with(':') && !rest.starts_with(char::is_whitespace) {
            continue;
        }
        if tool == SuppressionTool::Checkstyle {
            if marker == "CHECKSTYLE:OFF" {
                checkstyle_start.get_or_insert(start);
            } else if let Some(range_start) = checkstyle_start.take() {
                push_marker(
                    range_start,
                    start.saturating_sub(1),
                    tool,
                    Box::default(),
                    out,
                );
            }
            return;
        }
        let rest = rest.trim_start();
        let names = match rest.strip_prefix(':') {
            Some(names) => names,
            None if tool == SuppressionTool::Vlie => rest,
            None => "",
        };
        let names = names
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(SmolStr::new)
            .collect();
        push_marker(start, end, tool, names, out);
        return;
    }
}

pub(super) fn push_marker(
    start: usize,
    end: usize,
    tool: SuppressionTool,
    names: Box<[SmolStr]>,
    out: &mut Vec<Suppression>,
) {
    out.push(Suppression {
        scope: rowan::TextRange::new(
            rowan::TextSize::from(start as u32),
            rowan::TextSize::from(end as u32),
        ),
        names,
        source: SuppressionSource::Marker(tool),
    });
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    use super::super::suppressions;

    #[test]
    fn comment_markers_scope_and_vocabulary() {
        use super::super::SuppressionSource;
        use vlie_common::{Severity, SuppressionTool};

        let source = concat!(
            "class Demo {\n",
            "// CHECKSTYLE:OFF\n",
            "// CHECKSTYLE:OFF\n",
            "// CHECKSTYLE:ON\n",
            "// NOPMD reason\n",
            "// NOSONAR: java:S1481\n",
            "// nosemgrep: a.b, c.d\n",
            "// skipcq: JAVA-E001\n",
            "// vlie:ignore unused\n",
            "// vlie:ignore\n",
            "// NOPMDextra\n",
            "// nopmd\n",
            "// CHECKSTYLE:OFF\n",
            "}",
        );
        let (db, file) = TestDb::single_java(source);
        let entries = suppressions(db.db(), file);
        assert_eq!(entries.len(), 8);
        let marker = SuppressionSource::Marker;
        let checkstyle = entries
            .iter()
            .filter(|s| s.source == marker(SuppressionTool::Checkstyle))
            .collect::<Vec<_>>();
        assert_eq!(checkstyle.len(), 2);
        assert_eq!(usize::from(checkstyle[1].scope.end()), source.len());
        let unused = DiagnosticKind::UnusedLocalVariable;
        let import = DiagnosticKind::UnusedImport;
        let compiler = DiagnosticKind::RawTypeUse;
        for entry in entries.iter() {
            assert!(!entry.silences(DiagnosticKind::JInternalError, Severity::Error));
            assert!(!entry.silences(DiagnosticKind::TypeMismatch, Severity::Error));
            assert!(!entry.silences(compiler, Severity::Warning));
            assert!(!entry.silences(compiler, Severity::Error));
        }
        let pmd = entries
            .iter()
            .find(|s| s.source == marker(SuppressionTool::Pmd))
            .unwrap();
        assert!(pmd.silences(unused, Severity::Warning));
        let sonar = entries
            .iter()
            .find(|s| s.source == marker(SuppressionTool::Sonar))
            .unwrap();
        assert!(sonar.silences(unused, Severity::Warning));
        assert!(!sonar.silences(import, Severity::Warning));
        assert!(checkstyle[0].silences(import, Severity::Information));
        assert!(!checkstyle[0].silences(unused, Severity::Warning));
        let semgrep = entries
            .iter()
            .find(|s| s.source == marker(SuppressionTool::Semgrep))
            .unwrap();
        assert_eq!(semgrep.names.as_ref(), &["a.b", "c.d"]);
        let skipcq = entries
            .iter()
            .find(|s| s.source == marker(SuppressionTool::DeepSource))
            .unwrap();
        assert_eq!(skipcq.names.as_ref(), &["JAVA-E001"]);
    }

    #[test]
    fn markers_use_comment_tokens_and_crlf_lines() {
        let source = concat!(
            "class Demo {\r\nString s = \"// NOPMD\";\r\n",
            "/* // NOSONAR */\r\nint a; // vlie:ignore\r\nint b;\r\n}",
        );
        let (db, file) = TestDb::single_java(source);
        let entries = suppressions(db.db(), file);
        assert_eq!(entries.len(), 1);
        let scope = entries[0].scope;
        assert_eq!(
            &source[usize::from(scope.start())..usize::from(scope.end())],
            "int a; // vlie:ignore"
        );
    }
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source suppressions for `@SuppressWarnings`, `@Suppress`, `@SuppressLint`,
//! line comments, Checkstyle ranges, and XML `tools:ignore` (SPC-0240).
//!
//! [`suppressions`] reads one file's tree and text into owned scopes and names.
//! `all_diagnostics` uses each diagnostic's suppression offset to find
//! applicable scopes.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Severity, SuppressionTool, SyntaxKind};
use vlie_parser::ast::kotlin::{KtParamList, KtPropertyDecl};
use vlie_parser::{AstNode, SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};

mod markers;
use markers::{comment_marker, push_marker};

/// One suppression: the text it covers and the names it lists.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Suppression {
    /// The annotated declaration, expression, or use-site target, the whole
    /// file for `@file:Suppress`, a comment-selected line, or a Checkstyle range.
    pub scope: rowan::TextRange,
    /// The listed names, interpreted according to [`Self::source`].
    pub names: Box<[SmolStr]>,
    /// The source form and its suppression vocabulary.
    pub source: SuppressionSource,
}

/// The source form that determines which names a suppression recognizes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SuppressionSource {
    /// A Java `@SuppressWarnings` or deprecated declaration accepts Vlie codes,
    /// javac lint categories, `"all"` for `vlie_only` checks, and declared
    /// suppression names.
    Java,
    /// A Kotlin `@Suppress` accepts Vlie codes, kotlinc diagnostic names,
    /// `"all"` for `vlie_only` checks, and declared suppression names.
    Kotlin,
    /// A `// noinspection` comment accepts Vlie codes and declared Vlie or
    /// Android Lint names.
    Comment,
    /// An `@SuppressLint` annotation or XML `tools:ignore` attribute accepts
    /// Vlie codes and declared Android Lint issue IDs.
    AndroidLint,
    /// A same-line marker or Checkstyle range.
    Marker(SuppressionTool),
}

impl Suppression {
    /// Whether this suppression's names silence `kind`, wherever it covers,
    /// in a file where `kind`'s level before any configuration is `base`:
    /// the [`DiagnosticKind`] matcher of the source form decides, and a
    /// compiler error there answers to no name except where it says so.
    pub fn silences(&self, kind: DiagnosticKind, base: Severity) -> bool {
        if let SuppressionSource::Marker(tool) = self.source
            && self.names.is_empty()
        {
            return kind.suppressed_by_marker(tool, None, base);
        }
        self.names.iter().any(|name| match self.source {
            SuppressionSource::Java => kind.suppressed_by_lint_or_code(name, base),
            SuppressionSource::Kotlin => kind.suppressed_by_kotlinc_or_code(name, base),
            SuppressionSource::Comment => kind.suppressed_by_comment(name, base),
            SuppressionSource::AndroidLint => kind.suppressed_by_android_lint(name, base),
            SuppressionSource::Marker(tool) => kind.suppressed_by_marker(tool, Some(name), base),
        })
    }
}

/// Keep at most `cap` files' suppressions.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    suppressions::set_lru_capacity(db, cap);
}

/// Every suppression in `file`.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn suppressions(db: &dyn Db, file: SourceFile) -> Arc<[Suppression]> {
    let text = file.content(db);
    if file
        .path(db)
        .rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
    {
        return Arc::from(xml_tools_ignore_suppressions(text));
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let mut out = Vec::new();
    for node in root.descendants() {
        match node.kind() {
            SyntaxKind::ANNOTATION => java_annotation(&node, &mut out),
            SyntaxKind::KT_ANNOTATION => kotlin_annotation(&root, &node, &mut out),
            kind if is_deprecatable_java_declaration(kind) => java_deprecated(&node, &mut out),
            _ => {}
        }
    }
    let mut checkstyle_start = None;
    for token in root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::LINE_COMMENT)
    {
        noinspection(text, &token, &mut out);
        comment_marker(
            text,
            token.text(),
            usize::from(token.text_range().start()),
            &mut checkstyle_start,
            &mut out,
        );
    }
    if let Some(start) = checkstyle_start {
        push_marker(
            start,
            text.len(),
            SuppressionTool::Checkstyle,
            Box::default(),
            &mut out,
        );
    }
    Arc::from(out)
}

/// Whether one of `suppressions` covers `diagnostic`'s suppression offset,
/// its start unless the emitter named another, and names it, where the
/// diagnostic's level before any configuration is `base`.
pub fn is_suppressed(
    suppressions: &[Suppression],
    diagnostic: &Diagnostic,
    base: Severity,
) -> bool {
    let start = diagnostic.suppression_offset();
    suppressions
        .iter()
        .any(|s| s.scope.contains_inclusive(start) && s.silences(diagnostic.kind, base))
}

/// The last identifier of a name reference, so `java.lang.SuppressWarnings`
/// and `SuppressWarnings` both read as `SuppressWarnings`.
fn simple_name(name_ref: &SyntaxNode) -> Option<SmolStr> {
    name_ref
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .last()
        .map(|t| SmolStr::new(t.text()))
}

/// `@SuppressWarnings("a")` / `@SuppressLint("a")` (or array forms) on a Java
/// declaration covers the declaration it modifies.
fn java_annotation(annotation: &SyntaxNode, out: &mut Vec<Suppression>) {
    let Some(name_ref) = annotation.children().next() else {
        return;
    };
    let source = match simple_name(&name_ref).as_deref() {
        Some("SuppressWarnings") => SuppressionSource::Java,
        Some("SuppressLint") => SuppressionSource::AndroidLint,
        _ => return,
    };
    let Some(target) = vlie_parser::ast::java::Annotation::cast(annotation.clone())
        .and_then(|a| a.modified_declaration())
    else {
        return;
    };
    let names: Box<[SmolStr]> = annotation
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::STRING_LITERAL)
        .filter_map(|t| {
            let text = t.text();
            text.strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .map(SmolStr::new)
        })
        .collect();
    if !names.is_empty() {
        out.push(Suppression {
            scope: target.text_range(),
            names,
            source,
        });
    }
}

/// Whether a Java declaration of `kind` can be deprecated so that uses see it
/// (javac's `Symbol.isDeprecatableViaAnnotation`): a type, a method, a
/// constructor, a field or an enum constant, and no local variable,
/// parameter or package.
fn is_deprecatable_java_declaration(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::FIELD_DECL
            | SyntaxKind::ENUM_CONSTANT
    )
}

/// A deprecated Java declaration covers itself for `deprecation`, as javac's
/// `Lint.augment` drops that category inside a symbol it marks deprecated,
/// whether by `@Deprecated` or by a doc comment's `@deprecated` tag, so a
/// deprecated method's `@Deprecated` parameter or a call it makes to another
/// deprecated method is no warning.
fn java_deprecated(decl: &SyntaxNode, out: &mut Vec<Suppression>) {
    let annotated = vlie_parser::ast::java::modifier_annotations(decl).any(|a| {
        let name = a
            .syntax()
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .flat_map(|n| {
                n.descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| t.text().to_string())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
            .join(".");
        name == "Deprecated" || name == "java.lang.Deprecated"
    });
    if annotated || vlie_parser::doc_comment::deprecated_by_doc_comment(decl) {
        out.push(Suppression {
            scope: decl.text_range(),
            names: Box::new([SmolStr::new_static("deprecation")]),
            source: SuppressionSource::Java,
        });
    }
}

/// Selects the CST node covered by a Kotlin annotation.
fn kotlin_annotation_scope(root: &SyntaxNode, annotation: &SyntaxNode) -> Option<rowan::TextRange> {
    let parent = annotation.parent()?;
    let mut tokens = annotation
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let target = tokens.nth(1).filter(|token| {
        token.kind() == SyntaxKind::IDENT
            && tokens
                .next()
                .is_some_and(|colon| colon.kind() == SyntaxKind::COLON)
    });

    match target.as_ref().map(SyntaxToken::text) {
        Some("file") if parent == *root => Some(root.text_range()),
        Some(target) if parent.kind() == SyntaxKind::KT_MODIFIER_LIST => {
            let declaration = parent.parent()?;
            // Kotlin permits `@param:` on primary constructor parameters.
            if target == "param"
                && matches!(
                    declaration.kind(),
                    SyntaxKind::KT_CLASS_PARAM | SyntaxKind::KT_PARAM
                )
                && declaration
                    .parent()
                    .and_then(|list| list.parent())
                    .is_some_and(|owner| owner.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
            {
                return Some(declaration.text_range());
            }
            let property = KtPropertyDecl::cast(declaration)?;
            match target {
                "get" => property.getter().map(|getter| getter.syntax().text_range()),
                "set" => property.setter().map(|setter| setter.syntax().text_range()),
                "setparam" => {
                    let setter = property.setter()?;
                    let params = setter.syntax().children().find_map(KtParamList::cast)?;
                    params
                        .params()
                        .next()
                        .map(|param| param.syntax().text_range())
                }
                "property" => Some(property.syntax().text_range()),
                _ => None,
            }
        }
        None => match parent.kind() {
            SyntaxKind::KT_MODIFIER_LIST => parent.parent().map(|decl| decl.text_range()),
            SyntaxKind::KT_ANNOTATED_EXPR => Some(parent.text_range()),
            _ => None,
        },
        Some(_) => None,
    }
}

/// Records each `@Suppress` entry in a Kotlin annotation.
fn kotlin_annotation(root: &SyntaxNode, annotation: &SyntaxNode, out: &mut Vec<Suppression>) {
    let Some(scope) = kotlin_annotation_scope(root, annotation) else {
        return;
    };
    for entry in annotation
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
    {
        let Some(name_ref) = entry
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
            .last()
        else {
            continue;
        };
        let source = match simple_name(&name_ref).as_deref() {
            Some("Suppress") => SuppressionSource::Kotlin,
            Some("SuppressLint") => SuppressionSource::AndroidLint,
            _ => continue,
        };
        let names: Box<[SmolStr]> = entry
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
            .map(|arg| {
                arg.descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| t.kind() == SyntaxKind::STRING_TEMPLATE_PART)
                    .map(|t| t.text().to_string())
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty())
            .map(SmolStr::new)
            .collect();
        if !names.is_empty() {
            out.push(Suppression {
                scope,
                names,
                source,
            });
        }
    }
}

/// `// noinspection A, B` covers the line after the comment (REQ-1268).
fn noinspection(text: &str, comment: &SyntaxToken, out: &mut Vec<Suppression>) {
    let Some(rest) = comment
        .text()
        .strip_prefix("//")
        .map(str::trim_start)
        .and_then(|s| s.strip_prefix("noinspection"))
    else {
        return;
    };
    if !rest.starts_with(char::is_whitespace) {
        return;
    }
    let names: Box<[SmolStr]> = rest
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(SmolStr::new)
        .collect();
    if names.is_empty() {
        return;
    }
    let after = usize::from(comment.text_range().end());
    let Some(newline) = text.get(after..).and_then(|rest| rest.find('\n')) else {
        return;
    };
    let line_start = after + newline + 1;
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |n| line_start + n);
    out.push(Suppression {
        scope: rowan::TextRange::new(
            rowan::TextSize::from(line_start as u32),
            rowan::TextSize::from(line_end as u32),
        ),
        names,
        source: SuppressionSource::Comment,
    });
}

/// Parses Android Lint `tools:ignore="Id1,Id2"` attributes in XML source text,
/// returning one [`Suppression`] per annotated element covering from its
/// opening `<` through its matching closing `</tag>` (or `/>` when
/// self-closing).
pub fn xml_tools_ignore_suppressions(text: &str) -> Vec<Suppression> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;

    while i < len {
        // Skip XML comments `<!-- ... -->`.
        if bytes[i..].starts_with(b"<!--") {
            if let Some(end) = find_bytes(&bytes[i + 4..], b"-->") {
                i += 4 + end + 3;
                continue;
            }
            break;
        }
        // Skip CDATA sections `<![CDATA[ ... ]]>`.
        if bytes[i..].starts_with(b"<![CDATA[") {
            if let Some(end) = find_bytes(&bytes[i + 9..], b"]]>") {
                i += 9 + end + 3;
                continue;
            }
            break;
        }
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let open_start = i;
        let next = i + 1;
        if next >= len || matches!(bytes[next], b'/' | b'!' | b'?') {
            i += 1;
            continue;
        }
        // Read tag name.
        let mut name_end = next;
        while name_end < len && is_xml_name_byte(bytes[name_end]) {
            name_end += 1;
        }
        if name_end == next {
            i += 1;
            continue;
        }
        let tag_name = &text[next..name_end];

        // Scan opening tag attributes until unquoted `>` or `/>`.
        let mut pos = name_end;
        let mut in_quote: Option<u8> = None;
        let mut tag_close = None;
        let mut self_closing = false;
        while pos < len {
            let b = bytes[pos];
            if let Some(q) = in_quote {
                if b == q {
                    in_quote = None;
                }
                pos += 1;
            } else if b == b'"' || b == b'\'' {
                in_quote = Some(b);
                pos += 1;
            } else if b == b'>' {
                self_closing = pos > open_start && bytes[pos - 1] == b'/';
                tag_close = Some(pos + 1);
                break;
            } else {
                pos += 1;
            }
        }
        let Some(open_end) = tag_close else {
            break;
        };

        let header = &text[name_end..open_end];
        if let Some(names) = extract_tools_ignore_names(header) {
            let scope_end = if self_closing {
                open_end
            } else {
                find_xml_closing_tag_end(text, open_end, tag_name).unwrap_or(open_end)
            };
            out.push(Suppression {
                scope: rowan::TextRange::new(
                    rowan::TextSize::from(open_start as u32),
                    rowan::TextSize::from(scope_end as u32),
                ),
                names,
                source: SuppressionSource::AndroidLint,
            });
        }
        i = open_end;
    }

    out
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn is_xml_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':')
}

/// Extracts comma-separated issue IDs from `tools:ignore="..."` or `'...'`
/// inside an XML opening tag's attribute slice.
fn extract_tools_ignore_names(header: &str) -> Option<Box<[SmolStr]>> {
    let bytes = header.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        // Skip whitespace and non-name characters.
        while i < len && !is_xml_name_byte(bytes[i]) {
            if bytes[i] == b'"' || bytes[i] == b'\'' {
                let q = bytes[i];
                i += 1;
                while i < len && bytes[i] != q {
                    i += 1;
                }
            }
            i += 1;
        }
        let attr_start = i;
        while i < len && is_xml_name_byte(bytes[i]) {
            i += 1;
        }
        let attr_name = &header[attr_start..i];
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len || !matches!(bytes[i], b'"' | b'\'') {
            continue;
        }
        let quote = bytes[i];
        i += 1;
        let val_start = i;
        while i < len && bytes[i] != quote {
            i += 1;
        }
        if i >= len {
            break;
        }
        let val = &header[val_start..i];
        i += 1;

        if attr_name == "tools:ignore" {
            let names: Box<[SmolStr]> = val
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(SmolStr::new)
                .collect();
            if !names.is_empty() {
                return Some(names);
            }
        }
    }
    None
}

/// Finds the byte offset immediately after the matching `</tag_name>` for an
/// element whose opening tag ended at `start`, tracking nested same-name tags.
fn find_xml_closing_tag_end(text: &str, start: usize, tag_name: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut depth = 1usize;
    let mut i = start;
    while i < len {
        if bytes[i..].starts_with(b"<!--") {
            let end = find_bytes(&bytes[i + 4..], b"-->")?;
            i += 4 + end + 3;
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            let end = find_bytes(&bytes[i + 9..], b"]]>")?;
            i += 9 + end + 3;
            continue;
        }
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let is_close = i + 1 < len && bytes[i + 1] == b'/';
        let name_start = if is_close { i + 2 } else { i + 1 };
        if name_start >= len || matches!(bytes[name_start], b'!' | b'?') {
            i += 1;
            continue;
        }
        let mut name_end = name_start;
        while name_end < len && is_xml_name_byte(bytes[name_end]) {
            name_end += 1;
        }
        let name = &text[name_start..name_end];
        let mut pos = name_end;
        let mut in_quote: Option<u8> = None;
        let mut tag_end = None;
        let mut self_closing = false;
        while pos < len {
            let b = bytes[pos];
            if let Some(q) = in_quote {
                if b == q {
                    in_quote = None;
                }
                pos += 1;
            } else if b == b'"' || b == b'\'' {
                in_quote = Some(b);
                pos += 1;
            } else if b == b'>' {
                self_closing = !is_close && pos > name_start && bytes[pos - 1] == b'/';
                tag_end = Some(pos + 1);
                break;
            } else {
                pos += 1;
            }
        }
        let end = tag_end?;
        if name == tag_name {
            if is_close {
                depth -= 1;
                if depth == 0 {
                    return Some(end);
                }
            } else if !self_closing {
                depth += 1;
            }
        }
        i = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    use super::suppressions;

    #[test]
    fn kotlin_edit_refreshes_compiler_name_suppression_for_only_that_file() {
        let source = r#"
    @Suppress("UNRELATED")
    fun example() {
        var x = 1
        (x) = 2
    }
    "#;
        let edited = source.replace("UNRELATED", "wrapped_lhs_in_assignment_warning");
        let (mut warm, file) = TestDb::single_kotlin(source);
        let (other, _) = warm.add_kotlin("@file:Suppress(\"K09018\")\nclass Other");
        let other_entries = suppressions(warm.db(), other);
        let wrapped = DiagnosticKind::KWrappedLhsInAssignment;
        assert_eq!(
            crate::all_diagnostics(warm.db(), file)
                .iter()
                .filter(|diagnostic| diagnostic.kind == wrapped)
                .count(),
            1
        );

        warm.set_file_text(file, &edited);
        let diagnostics = crate::all_diagnostics(warm.db(), file);
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.kind != wrapped)
        );
        let (mut fresh, fresh_file) = TestDb::single_kotlin(&edited);
        fresh.add_kotlin("@file:Suppress(\"K09018\")\nclass Other");
        assert_eq!(diagnostics, crate::all_diagnostics(fresh.db(), fresh_file));
        assert_eq!(
            suppressions(warm.db(), file),
            suppressions(fresh.db(), fresh_file)
        );
        assert!(Arc::ptr_eq(&other_entries, &suppressions(warm.db(), other)));
    }

    #[test]
    fn java_and_kotlin_suppress_lint_and_comment_names_are_parsed() {
        let java_source = r#"
import java.util.List;

class Demo {
    @SuppressLint("UnknownNullness")
    void a() {}

    @SuppressWarnings("unused")
    void b() {
        // noinspection unused
        int x = 1;
    }
}
"#;
        let (db, java_file) = TestDb::single_java(java_source);
        let java_supps = suppressions(db.db(), java_file);
        assert_eq!(java_supps.len(), 3);
        assert_eq!(java_supps[0].source, super::SuppressionSource::AndroidLint);
        assert_eq!(java_supps[0].names.as_ref(), &["UnknownNullness"]);
        assert_eq!(java_supps[1].source, super::SuppressionSource::Java);
        assert_eq!(java_supps[1].names.as_ref(), &["unused"]);
        assert_eq!(java_supps[2].source, super::SuppressionSource::Comment);
        assert_eq!(java_supps[2].names.as_ref(), &["unused"]);
        assert!(java_supps[2].silences(
            DiagnosticKind::UnusedLocalVariable,
            vlie_common::Severity::Warning
        ));
        assert!(
            !java_supps[2].silences(DiagnosticKind::RawTypeUse, vlie_common::Severity::Warning)
        );

        let kt_source = r#"
@SuppressLint("UnknownNullness")
fun f() {
    //noinspection UnknownNullness
    val x = 1
}
"#;
        let (kt_db, kt_file) = TestDb::single_kotlin(kt_source);
        let kt_supps = suppressions(kt_db.db(), kt_file);
        assert_eq!(kt_supps.len(), 2);
        assert_eq!(kt_supps[0].source, super::SuppressionSource::AndroidLint);
        assert_eq!(kt_supps[0].names.as_ref(), &["UnknownNullness"]);
        assert!(kt_supps[0].silences(
            DiagnosticKind::KPlatformTypeCoercion,
            vlie_common::Severity::Warning
        ));
        assert_eq!(kt_supps[1].source, super::SuppressionSource::Comment);
        assert_eq!(kt_supps[1].names.as_ref(), &["UnknownNullness"]);
        assert!(kt_supps[1].silences(
            DiagnosticKind::KPlatformTypeCoercion,
            vlie_common::Severity::Warning
        ));
    }

    #[test]
    fn xml_tools_ignore_parses_scopes_and_silences_mapped_id_only() {
        let xml = r#"<LinearLayout xmlns:tools="http://schemas.android.com/tools" tools:ignore="IdOne, UnknownNullness">
    <LinearLayout>
        <TextView android:id="@+id/inner" />
    </LinearLayout>
    <ImageView tools:ignore='K46001' />
</LinearLayout>
<View android:id="@+id/outside" />
"#;
        let supps = super::xml_tools_ignore_suppressions(xml);
        assert_eq!(supps.len(), 2);
        assert_eq!(supps[0].source, super::SuppressionSource::AndroidLint);
        assert_eq!(supps[0].names.as_ref(), &["IdOne", "UnknownNullness"]);
        assert_eq!(supps[1].source, super::SuppressionSource::AndroidLint);
        assert_eq!(supps[1].names.as_ref(), &["K46001"]);

        let inner_offset = xml.find("inner").unwrap() as u32;
        let outside_offset = xml.find("outside").unwrap() as u32;
        let inner_range = rowan::TextRange::new(inner_offset.into(), (inner_offset + 5).into());
        let outside_range =
            rowan::TextRange::new(outside_offset.into(), (outside_offset + 7).into());

        let mapped_inside =
            vlie_common::Diagnostic::new(DiagnosticKind::KPlatformTypeCoercion, inner_range);
        let mapped_outside =
            vlie_common::Diagnostic::new(DiagnosticKind::KPlatformTypeCoercion, outside_range);
        let unrelated_inside =
            vlie_common::Diagnostic::new(DiagnosticKind::KDivisionByZero, inner_range);

        assert!(super::is_suppressed(
            &supps,
            &mapped_inside,
            vlie_common::Severity::Warning
        ));
        assert!(!super::is_suppressed(
            &supps,
            &mapped_outside,
            vlie_common::Severity::Warning
        ));
        assert!(!super::is_suppressed(
            &supps,
            &unrelated_inside,
            vlie_common::Severity::Warning
        ));
    }

    #[test]
    fn xml_tools_ignore_handles_non_ascii_comments_and_cdata_without_panicking() {
        let xml = concat!(
            "<!-- café comment -->\n",
            "<a>café 🎉</a>\n",
            "<LinearLayout tools:ignore=\"UnknownNullness\">\n",
            "    <!-- résumé -->\n",
            "    <TextView text=\"café 🎉\"><![CDATA[naïve <LinearLayout> text]]></TextView>\n",
            "</LinearLayout>\n",
            "<View text=\"outside café\" />\n",
        );
        let supps = super::xml_tools_ignore_suppressions(xml);
        assert_eq!(supps.len(), 1);
        assert_eq!(supps[0].names.as_ref(), &["UnknownNullness"]);
        let inside = xml.find("TextView").unwrap() as u32;
        let outside = xml.find("outside").unwrap() as u32;
        assert!(supps[0].scope.contains_inclusive(inside.into()));
        assert!(!supps[0].scope.contains_inclusive(outside.into()));
    }
}

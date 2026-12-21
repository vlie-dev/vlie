// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J08040 and J08041: a constant string a class file can't hold (JVMS 4.4.7).
//!
//! javac writes every constant string a class emits, the value of a constant
//! field and of each constant expression its code loads, as one `Utf8` entry
//! of the constant pool, whose length is an unsigned 16-bit count of bytes.
//! `Gen.checkStringConstant` rejects a value of 65,535 or more UTF-16 units
//! (`limit.string`) once per class, at the first one it generates; a class
//! with none of those that still writes an entry of more than 65,535 bytes in
//! modified UTF-8 fails in `PoolWriter`, reported at the class
//! (`limit.string.overflow`). Both are class-file checks, so their codes
//! carry the flow stage.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;
use vlie_types::constant::Constant;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The most bytes, and so the most UTF-16 units less one, a constant pool
/// string takes (`PoolWriter.MAX_STRING_LENGTH`).
const MAX_STRING_LENGTH: usize = 0xFFFF;

pub struct StringConstantLimitsCheck;

impl SemanticCheck for StringConstantLimitsCheck {
    fn name(&self) -> &'static str {
        "StringConstantLimitsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ConstantStringTooLong,
            DiagnosticKind::ConstantStringEncodingTooLong,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(StringConstantLimitsVisitor)
    }
}

struct StringConstantLimitsVisitor;

impl SemanticVisitor for StringConstantLimitsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SOURCE_FILE]
    }

    fn visit(&mut self, root: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let mut by_class: FxHashMap<SyntaxNode, Vec<Emitted>> = FxHashMap::default();
        for string in emitted_strings(cx, root) {
            by_class
                .entry(string.class.clone())
                .or_default()
                .push(string);
        }
        let mut classes: Vec<_> = by_class.into_iter().collect();
        classes.sort_by_key(|(class, _)| class.text_range().start());
        for (class, mut strings) in classes {
            // The order javac generates a class's code in: the values of its
            // constant `static` fields first, then its methods and
            // constructors, and its `static` initialization last.
            strings.sort_by_key(|s| (s.rank, s.range.start()));
            if let Some(long) = strings.iter().find(|s| s.utf16_len >= MAX_STRING_LENGTH) {
                out.push(Diagnostic::new(
                    DiagnosticKind::ConstantStringTooLong,
                    long.range,
                ));
            } else if let Some(wide) = strings
                .iter()
                .find(|s| modified_utf8_len(&s.value) > MAX_STRING_LENGTH)
            {
                let start: String = wide.value.chars().take(20).collect();
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ConstantStringEncodingTooLong,
                    class_position(&class),
                    [SmolStr::new(start)],
                ));
            }
        }
    }
}

/// A constant string a class writes to its constant pool.
struct Emitted {
    /// The class whose class file holds it: its declaration, or the body of
    /// an anonymous class or an enum constant.
    class: SyntaxNode,
    /// The constant expression, outermost in its body.
    range: rowan::TextRange,
    /// When javac generates it within the class: 0 for a constant `static`
    /// field's value, 1 for a method's, a constructor's or an instance
    /// initializer's code, 2 for the class's `static` initialization.
    rank: u8,
    value: SmolStr,
    utf16_len: usize,
}

/// Every outermost constant string expression of the file's bodies, which
/// javac folds into one value and loads, or writes as a field's value.
fn emitted_strings(cx: &SemanticContext<'_>, root: &SyntaxNode) -> Vec<Emitted> {
    let db = cx.db();
    let mut bodies = cx.functions();
    bodies.extend(vlie_hir::file_field_initializers(db, cx.file()));
    let mut out = Vec::new();
    for func in bodies {
        let constants = vlie_resolve::constant::body_constants(db, func);
        let bwsm = vlie_hir::function_body(db, func);
        let ranges: Vec<rowan::TextRange> = bwsm
            .body
            .exprs
            .iter()
            .filter(|(id, _)| constants.get(*id).is_some())
            .filter_map(|(id, _)| bwsm.source_map.expr_map_back.get(id)?.as_ref())
            .map(|ptr| ptr.range)
            .collect();
        for (id, _) in bwsm.body.exprs.iter() {
            let Some(Constant::String(value)) = constants.get(id) else {
                continue;
            };
            let Some(range) = bwsm
                .source_map
                .expr_map_back
                .get(id)
                .and_then(|ptr| ptr.as_ref())
                .map(|ptr| ptr.range)
            else {
                continue;
            };
            // Only the outermost constant expression is generated: javac
            // loads its folded value and never visits the operands.
            if ranges
                .iter()
                .any(|r| *r != range && r.contains_range(range))
            {
                continue;
            }
            let Some(node) = covering_node(root, range) else {
                continue;
            };
            let Some(class) = owning_class(&node) else {
                continue;
            };
            out.push(Emitted {
                rank: generation_rank(&node, &class),
                class,
                range,
                utf16_len: value.encode_utf16().count(),
                value: value.clone(),
            });
        }
    }
    out
}

fn covering_node(root: &SyntaxNode, range: rowan::TextRange) -> Option<SyntaxNode> {
    match root.covering_element(range) {
        rowan::NodeOrToken::Node(n) => Some(n),
        rowan::NodeOrToken::Token(t) => t.parent(),
    }
}

/// The class whose class file holds code at `node`: the nearest enclosing
/// declaration of a class, interface, enum, record or annotation interface,
/// or the body of an anonymous class or of an enum constant.
fn owning_class(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.ancestors().find(|a| match a.kind() {
        SyntaxKind::CLASS_DECL
        | SyntaxKind::INTERFACE_DECL
        | SyntaxKind::ENUM_DECL
        | SyntaxKind::RECORD_DECL
        | SyntaxKind::ANNOTATION_DECL => true,
        SyntaxKind::CLASS_BODY => a
            .parent()
            .is_some_and(|p| matches!(p.kind(), SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT)),
        _ => false,
    })
}

/// When javac generates the code at `node` within `class` (`Gen.genClass`):
/// `normalizeDefs` checks a constant `static` field's value first, the
/// methods and constructors, which hold the instance initialization, follow
/// in order, and the `static` initialization comes last.
fn generation_rank(node: &SyntaxNode, class: &SyntaxNode) -> u8 {
    let Some(member) = node.ancestors().take_while(|a| a != class).find(|a| {
        matches!(
            a.kind(),
            SyntaxKind::FIELD_DECL | SyntaxKind::INITIALIZER_BLOCK
        )
    }) else {
        return 1;
    };
    let in_interface = matches!(
        class.kind(),
        SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL
    );
    let modifier = |kind: SyntaxKind| {
        member
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .flat_map(|list| list.children_with_tokens())
            .any(|t| t.kind() == kind)
            || member.children_with_tokens().any(|t| t.kind() == kind)
    };
    let is_static = in_interface || modifier(SyntaxKind::STATIC_KW);
    let is_final = in_interface || modifier(SyntaxKind::FINAL_KW);
    match (member.kind(), is_static, is_final) {
        (SyntaxKind::FIELD_DECL, true, true) => 0,
        (_, true, _) => 2,
        _ => 1,
    }
}

/// The length of `value` in the modified UTF-8 of a class file (JVMS 4.4.7):
/// one byte for U+0001 to U+007F, two for U+0000 and up to U+07FF, three for
/// the rest of the basic plane, and six for a supplementary character, which
/// is written as two surrogates.
fn modified_utf8_len(value: &str) -> usize {
    value
        .chars()
        .map(|c| match c as u32 {
            0 => 2,
            1..=0x7F => 1,
            0x80..=0x7FF => 2,
            0x800..=0xFFFF => 3,
            _ => 6,
        })
        .sum()
}

/// Where javac reports a class's pool overflow: the class's header, or the
/// `new` expression up to an anonymous body, or the enum constant's name.
fn class_position(class: &SyntaxNode) -> rowan::TextRange {
    if class.kind() == SyntaxKind::CLASS_BODY
        && let Some(parent) = class.parent()
    {
        let start = parent.text_range().start();
        let end = class.text_range().start();
        return if start < end {
            rowan::TextRange::new(start, end)
        } else {
            parent.text_range()
        };
    }
    vlie_parser::positioning::declaration_header(class)
}

#[cfg(test)]
mod tests {
    use super::modified_utf8_len;

    #[test]
    fn modified_utf8_counts_nul_and_supplementary_characters_as_a_class_file_does() {
        assert_eq!(modified_utf8_len("a"), 1);
        assert_eq!(modified_utf8_len("\0"), 2);
        assert_eq!(modified_utf8_len("\u{e9}"), 2);
        assert_eq!(modified_utf8_len("\u{4e00}"), 3);
        assert_eq!(modified_utf8_len("\u{1F600}"), 6);
    }
}

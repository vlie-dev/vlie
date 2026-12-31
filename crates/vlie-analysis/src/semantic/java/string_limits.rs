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
//! (`limit.string.overflow`), and only for the first class of a file that
//! fails. Both are class-file checks, so their codes
//! carry the flow stage.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, JvmString, SyntaxKind};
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
        let mut classes: Vec<_> = emitted_strings(cx, root).into_iter().collect();
        // javac generates a class after the ones inside it. It writes none
        // once one failed, so it finds no further string too long to write,
        // but still generates their code.
        classes.sort_by_key(|(class, _)| {
            let range = class.text_range();
            (range.end(), std::cmp::Reverse(range.start()))
        });
        let mut writes_classes = true;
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
                writes_classes = false;
            } else if writes_classes
                && let Some(wide) = strings
                    .iter()
                    .find(|s| s.value.to_modified_utf8().len() > MAX_STRING_LENGTH)
            {
                writes_classes = false;
                let start: String = wide.value.to_string_lossy().chars().take(20).collect();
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
    /// The constant expression, outermost in its body.
    range: rowan::TextRange,
    /// When javac generates it within the class: 0 for a constant `static`
    /// field's value, 1 for a method's, a constructor's or an instance
    /// initializer's code, 2 for the class's `static` initialization.
    rank: u8,
    value: JvmString,
    utf16_len: usize,
}

/// A UTF-16 unit takes at most three modified UTF-8 bytes (JVMS 4.4.7).
/// A shorter string fits either limit, even with lone surrogates.
const ALWAYS_FITS: usize = MAX_STRING_LENGTH / 3;

/// Outermost constant strings that could overflow, grouped by the class
/// whose constant pool they enter. An enclosing constant of any type
/// consumes its operands, even when it doesn't generate a string.
fn emitted_strings(
    cx: &SemanticContext<'_>,
    root: &SyntaxNode,
) -> FxHashMap<SyntaxNode, Vec<Emitted>> {
    let db = cx.db();
    let mut bodies = cx.functions();
    bodies.extend(vlie_hir::file_field_initializers(db, cx.file()));
    let mut out = FxHashMap::default();
    for func in bodies {
        let constants = vlie_resolve::constant::body_constants(db, func);
        let bwsm = vlie_hir::function_body(db, func);
        // The UTF-8 length bounds the UTF-16 length from above. Most
        // bodies need neither a source map walk nor a range sort.
        if !bwsm.body.exprs.iter().any(|(id, _)| {
            matches!(constants.get(id), Some(Constant::String(value))
                if value.as_str().is_none_or(|text| text.len() > ALWAYS_FITS))
        }) {
            continue;
        }
        let base = vlie_hir::body_base_offset(db, func);
        let mut ranges: Vec<_> = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, _)| {
                let value = constants.get(id)?;
                let range = bwsm.source_map.expr_source(id)?.as_ref()?.file_range(base);
                Some((range, value))
            })
            .collect();
        retain_outermost(&mut ranges);
        for (range, value) in ranges {
            let Constant::String(value) = value else {
                continue;
            };
            let utf16_len = value.utf16_len();
            if utf16_len <= ALWAYS_FITS {
                continue;
            }
            let Some(node) = covering_node(root, range) else {
                continue;
            };
            let Some(class) = owning_class(&node) else {
                continue;
            };
            let rank = generation_rank(&node, &class);
            out.entry(class).or_insert_with(Vec::new).push(Emitted {
                rank,
                range,
                utf16_len,
                value: value.clone(),
            });
        }
    }
    out
}

/// Sort outer ranges before their operands. Every earlier constant starts
/// no later, so the farthest end determines whether one encloses this range.
fn retain_outermost<T>(ranges: &mut Vec<(rowan::TextRange, T)>) {
    ranges.sort_by_key(|(range, _)| (range.start(), std::cmp::Reverse(range.end())));
    let mut farthest: Option<rowan::TextRange> = None;
    ranges.retain(|&(range, _)| {
        #[cfg(test)]
        RANGE_VISITS.set(RANGE_VISITS.get() + 1);
        if farthest.is_some_and(|outer| outer != range && outer.contains_range(range)) {
            return false;
        }
        farthest = Some(range);
        true
    });
}

#[cfg(test)]
thread_local! {
    static RANGE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
    use rowan::TextRange;

    use super::*;

    #[test]
    fn constant_ranges_are_visited_once() {
        let span = |from: u32, to: u32| TextRange::new(from.into(), to.into());
        let mut constants = Vec::new();
        for start in (0..20_000).step_by(4).rev() {
            constants.extend([
                (span(start, start + 1), 0),
                (span(start + 1, start + 2), 1),
                (span(start, start + 3), 2),
                (span(start, start + 3), 3),
            ]);
        }
        RANGE_VISITS.set(0);
        retain_outermost(&mut constants);
        assert_eq!(RANGE_VISITS.get(), 20_000);
        assert_eq!(constants.len(), 10_000);
        // Equal ranges aren't proper subexpressions of each other.
        let (pairs, remainder) = constants.as_chunks::<2>();
        assert!(remainder.is_empty());
        for [left, right] in pairs {
            assert_eq!(left.0, right.0);
            assert_eq!((left.1, right.1), (2, 3));
        }

        // An operand ending at the boundary is folded into the first
        // constant. The adjacent constant starting there survives.
        let mut adjacent = vec![(span(2, 4), 2), (span(1, 2), 1), (span(0, 2), 0)];
        retain_outermost(&mut adjacent);
        assert_eq!(adjacent, [(span(0, 2), 0), (span(2, 4), 2)]);
    }
}

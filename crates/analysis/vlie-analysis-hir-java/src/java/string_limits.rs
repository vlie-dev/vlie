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
//! fails. Both are class-file checks, so their codes carry the flow stage.
//!
//! From Java 9 a concatenation that isn't constant loads none of its constant
//! operands: `StringConcat.IndyConstants` writes them into the recipe it
//! gives `StringConcatFactory`, one entry that only `PoolWriter` checks.
//!
//! javac generates no code that a constant keeps from running, however the
//! condition reaches it: `Lower` drops the branch of a condition it folds,
//! and `Gen` leaves out every statement and branch it can't get to. The flow
//! graph knows this code ([`vlie_cfg_queries::never_run_exprs`]). Whether javac still
//! generates the body of a lambda there depends on its version and on which
//! of the two drops it, so none is reported.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::{JavaVersion, JvmString};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    BinaryOp, Body, Expr, ExprId, FunctionLoc, HirNode, LiteralKind, MatchArm, Pat, PatId,
    each_child,
};
use vlie_parse_queries::SyntaxNode;
use vlie_name_resolution::constant::BodyConstants;
use vlie_salsa::{Db, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::TypeKind;
use vlie_type_model::constant::{Constant, ConstantString};

use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// The most bytes, and so the most UTF-16 units less one, a constant pool
/// string takes (`PoolWriter.MAX_STRING_LENGTH`).
const MAX_STRING_LENGTH: usize = 0xFFFF;

/// The most operands one recipe takes (`StringConcat.Indy.split`).
const MAX_RECIPE_OPERANDS: usize = 200;

/// J08040 and J08041 for the strings each class of a file writes to its
/// constant pool.
pub struct StringConstantLimitsCheck;

impl HirFileCheck for StringConstantLimitsCheck {
    fn name(&self) -> &'static str {
        "StringConstantLimitsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ConstantStringTooLong,
            DiagnosticKind::ConstantStringEncodingTooLong,
        ]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let mut by_class: FxHashMap<SyntaxNode, Vec<Emitted>> = FxHashMap::default();
        for string in emitted_strings(cx, &cx.cst_root()) {
            by_class
                .entry(string.class.clone())
                .or_default()
                .push(string);
        }
        let mut classes: Vec<_> = by_class.into_iter().collect();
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
            if let Some(long) = strings.iter().find(|s| s.entry.is_rejected_by_gen()) {
                out.push(Diagnostic::new(
                    DiagnosticKind::ConstantStringTooLong,
                    long.range,
                ));
                writes_classes = false;
            } else if writes_classes
                && let Some(wide) = strings.iter().find(|s| s.entry.overflows())
            {
                writes_classes = false;
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ConstantStringEncodingTooLong,
                    class_position(&class),
                    [wide.entry.start()],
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
    /// The constant expression, outermost in its body, with the parentheses
    /// around it.
    range: rowan::TextRange,
    /// When javac generates it within the class: 0 for a constant `static`
    /// field's value, 1 for a method's, a constructor's or an instance
    /// initializer's code, 2 for the class's `static` initialization.
    rank: u8,
    entry: Entry,
}

/// The entry of the constant pool that holds a string.
enum Entry {
    /// A value that code loads or a field has.
    Value(ConstantString),
    /// An argument of a bootstrap method.
    Argument(ConstantString),
    /// The recipe of a concatenation: the text of its constant operands and
    /// one character for each other operand.
    Recipe {
        constants: Vec<ConstantString>,
        others: usize,
    },
}

impl Entry {
    /// Whether `Gen.checkStringConstant` rejects it, which reads
    /// what code loads and no argument of a bootstrap method.
    fn is_rejected_by_gen(&self) -> bool {
        matches!(self, Entry::Value(value) if value.utf16_len() >= MAX_STRING_LENGTH)
    }

    /// Whether it takes more bytes in modified UTF-8 than an entry holds.
    fn overflows(&self) -> bool {
        let (constants, others) = match self {
            Entry::Value(value) | Entry::Argument(value) => (std::slice::from_ref(value), 0),
            Entry::Recipe { constants, others } => (&constants[..], *others),
        };
        // Every unit takes at least one byte, so a value too long to have
        // its text kept is too long for an entry.
        let mut bytes = others;
        constants.iter().any(|constant| {
            // The length of a string that can't exist is `usize::MAX`.
            bytes = bytes.saturating_add(
                constant
                    .text()
                    .map_or(constant.utf16_len(), |text| text.to_modified_utf8().len()),
            );
            bytes > MAX_STRING_LENGTH
        })
    }

    /// The first characters of its text.
    fn start(&self) -> SmolStr {
        let first = match self {
            Entry::Value(value) | Entry::Argument(value) => Some(value),
            Entry::Recipe { constants, .. } => constants.first(),
        };
        first.map(|value| value.start().into()).unwrap_or_default()
    }
}

/// Every string the bodies of the file put in a constant pool that can be too
/// long for it.
fn emitted_strings(cx: &SemanticContext<'_>, root: &SyntaxNode) -> Vec<Emitted> {
    let db = cx.db();
    let recipes =
        vlie_salsa::resolve_target_versions(db, cx.file().file_id(db)).java >= JavaVersion(9);
    let mut bodies = cx.functions();
    bodies.extend(vlie_hir_queries::file_field_initializers(db, cx.file()));
    let mut out = Vec::new();
    for func in bodies {
        let constants = vlie_name_resolution::constant::body_constants(db, func);
        let bwsm = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let strings = BodyStrings {
            db,
            func,
            body: &bwsm.body,
            constants: &constants,
            recipes,
            found: Vec::new(),
        };
        let mut found = strings.collect();
        if !found.is_empty()
            && let Some(graph) = vlie_cfg_queries::body_flow_graph(db, func)
        {
            let never_run = vlie_cfg_queries::never_run_exprs(&graph);
            found.retain(|(expr, _)| !never_run.contains(expr));
        }
        for (expr, entry) in found {
            // javac reports a constant in parentheses at the outermost `(`.
            let parentheses = constants
                .get(expr)
                .and_then(|_| bwsm.source_map.parenthesized_range_at(&expr, body_base));
            let Some(range) = parentheses.or_else(|| {
                let ptr = bwsm.source_map.expr_source(expr)?.as_ref()?;
                Some(ptr.file_range(body_base))
            }) else {
                continue;
            };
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
                entry,
            });
        }
    }
    out
}

/// The strings `Gen` and `StringConcat` put in the constant pool for `body`
/// that can be too long for it if they generate all of it, each with its
/// expression. An outermost constant expression is loaded by its folded value
/// and its operands are never visited.
struct BodyStrings<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &'a Body<'db>,
    constants: &'a BodyConstants<'db>,
    /// Whether a concatenation that isn't constant writes a recipe.
    recipes: bool,
    found: Vec<(ExprId<'db>, Entry)>,
}

impl<'db> BodyStrings<'_, 'db> {
    fn collect(mut self) -> Vec<(ExprId<'db>, Entry)> {
        let mut pending: Vec<HirNode<'db>> = Vec::new();
        pending.extend(self.body.body_expr.map(HirNode::Expr));
        while let Some(node) = pending.pop() {
            let Some(expr) = node.as_expr() else {
                each_child(self.body, node, |child| pending.push(child));
                continue;
            };
            match self.constants.get(expr) {
                Some(Constant::String(value)) => {
                    if may_overflow(value.utf16_len()) {
                        self.found.push((expr, Entry::Value(value.clone())));
                    }
                    continue;
                }
                Some(_) => continue,
                None => {}
            }
            let body = self.body;
            match body.exprs[expr] {
                Expr::Match {
                    scrutinee,
                    ref arms,
                    ..
                } => {
                    pending.push(HirNode::Expr(scrutinee));
                    self.record_labels(expr, arms);
                    for arm in arms {
                        pending.extend(arm.guard.map(HirNode::Expr));
                        pending.push(HirNode::Expr(arm.body));
                    }
                }
                _ if self.recipes
                    && let Some(operands) = self.concatenated(expr) =>
                {
                    let others = operands
                        .iter()
                        .filter(|o| self.constants.get(**o).is_none());
                    pending.extend(others.copied().map(HirNode::Expr));
                }
                _ => each_child(self.body, node, |child| pending.push(child)),
            }
        }
        self.found
    }

    /// Record the string labels of the `switch` `expr`. A label is a constant,
    /// so its expression has nothing else to visit. javac compares the
    /// selector with each label at the `switch` (`Lower.visitStringSwitch`).
    /// In a pattern switch the labels are arguments of a bootstrap method
    /// (`TransPatterns.handleSwitch`), which `Gen` doesn't check.
    fn record_labels(&mut self, expr: ExprId<'db>, arms: &[MatchArm<'db>]) {
        let mut labels = Vec::new();
        let mut is_pattern_switch = false;
        let mut pending: Vec<PatId<'db>> = arms.iter().map(|arm| arm.pat).collect();
        while let Some(pat) = pending.pop() {
            match &self.body.pats[pat] {
                Pat::Or(pats) => pending.extend(pats),
                Pat::Literal(label) => match self.constants.get(*label) {
                    Some(Constant::String(value)) if may_overflow(value.utf16_len()) => {
                        labels.push(value.clone());
                    }
                    Some(_) => {}
                    None => {
                        is_pattern_switch |= matches!(
                            &self.body.exprs[*label],
                            Expr::Literal(literal) if literal.kind == LiteralKind::Null
                        );
                    }
                },
                Pat::Bind { .. } | Pat::TypeTest { .. } | Pat::Destructure { .. } => {
                    is_pattern_switch = true;
                }
                Pat::Missing | Pat::Wild => {}
            }
        }
        self.found.extend(labels.into_iter().rev().map(|label| {
            let entry = if is_pattern_switch {
                Entry::Argument(label)
            } else {
                Entry::Value(label)
            };
            (expr, entry)
        }));
    }

    /// The operands of the addition `expr`, which isn't constant, after the
    /// recipes of one that concatenates a constant string are recorded.
    /// `None` for any other expression. An addition of numbers gives its
    /// operands too, so none among them is flattened a second time.
    fn concatenated(&mut self, expr: ExprId<'db>) -> Option<Vec<ExprId<'db>>> {
        let operands = self.operands(expr, |_| true)?;
        let mut has_string = false;
        let mut units = operands.len();
        for &operand in &operands {
            if let Some(constant) = self.constants.get(operand) {
                has_string |= matches!(constant, Constant::String(_));
                units = units.saturating_add(constant.java_string().utf16_len());
            }
        }
        if has_string && may_overflow(units) {
            // An addition of numbers among the operands is one of them.
            let types = &vlie_inference_bodies::inference(self.db, self.func).expr_types;
            let is_string = |expr: ExprId<'db>| {
                types.get(expr).is_some_and(|ty| {
                    matches!(ty.kind(self.db), TypeKind::Applied { base, .. }
                        if base.is(self.db, WellKnownType::JavaLangString))
                })
            };
            for operands in self.operands(expr, is_string)?.chunks(MAX_RECIPE_OPERANDS) {
                self.record_recipe(expr, operands);
            }
        }
        Some(operands)
    }

    /// The operands of the `+` or `+=` `expr` from the left, with those of
    /// each addition among them that `is_flattened` accepts in its place
    /// (`StringConcat.collectAll`). `None` for any other expression.
    fn operands(
        &self,
        expr: ExprId<'db>,
        is_flattened: impl Fn(ExprId<'db>) -> bool,
    ) -> Option<Vec<ExprId<'db>>> {
        let addition = |expr: ExprId<'db>| match self.body.exprs[expr] {
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Add,
            } => Some([rhs, lhs]),
            _ => None,
        };
        let mut pending = match self.body.exprs[expr] {
            Expr::CompoundAssign {
                target,
                value,
                op: BinaryOp::Add,
            } => vec![value, target],
            _ => addition(expr)?.to_vec(),
        };
        let mut operands = Vec::new();
        while let Some(operand) = pending.pop() {
            #[cfg(test)]
            OPERAND_READS.set(OPERAND_READS.get() + 1);
            let is_constant = self.constants.get(operand).is_some();
            match addition(operand).filter(|_| !is_constant && is_flattened(operand)) {
                Some(parts) => pending.extend(parts),
                None => operands.push(operand),
            }
        }
        Some(operands)
    }

    /// Record what `StringConcat.IndyConstants` writes for `operands`: their
    /// recipe, and by itself each constant that holds a character with a
    /// meaning in a recipe.
    fn record_recipe(&mut self, expr: ExprId<'db>, operands: &[ExprId<'db>]) {
        let mut constants = Vec::new();
        let mut others = 0;
        for &operand in operands {
            match self.constants.get(operand).map(Constant::java_string) {
                Some(value) if value.text().is_some_and(has_recipe_tag) => {
                    self.found.push((expr, Entry::Argument(value)));
                    others += 1;
                }
                Some(value) => constants.push(value),
                None => others += 1,
            }
        }
        self.found.push((expr, Entry::Recipe { constants, others }));
    }
}

#[cfg(test)]
thread_local! {
    /// How many operands [`BodyStrings::operands`] read.
    static OPERAND_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether a string of so many UTF-16 units can take more bytes than an
/// entry of the constant pool holds: a unit takes at most three.
fn may_overflow(units: usize) -> bool {
    units > MAX_STRING_LENGTH / 3
}

/// Whether `text` holds a character that stands for an operand or a constant
/// in a recipe (`StringConcatFactory.makeConcatWithConstants`).
fn has_recipe_tag(text: &JvmString) -> bool {
    text.to_units().iter().any(|unit| matches!(unit, 1 | 2))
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
    vlie_parse_queries::positioning::declaration_header(class)
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// A chain of additions is flattened once from its outermost one, not
    /// again from each addition inside it.
    #[test]
    fn a_chain_of_additions_reads_each_operand_once() {
        const ADDITIONS: usize = 100;
        for first in ["i", "\"\""] {
            let chain = " + i".repeat(ADDITIONS);
            let source = format!("class T {{ Object f(int i) {{ return {first}{chain}; }} }}");
            let (mut db, file) = TestDb::single_java(&source);
            db.seal_workspace();
            let db = db.db();
            OPERAND_READS.set(0);
            for func in vlie_hir_queries::file_functions(db, file) {
                let bwsm = vlie_hir_queries::function_body(db, func);
                let constants = vlie_name_resolution::constant::body_constants(db, func);
                let strings = BodyStrings {
                    db,
                    func,
                    body: &bwsm.body,
                    constants: &constants,
                    recipes: true,
                    found: Vec::new(),
                };
                assert!(strings.collect().is_empty(), "{first}");
            }
            // Each addition but the outermost one, and each term.
            assert_eq!(OPERAND_READS.get(), 2 * ADDITIONS, "{first}");
        }
    }

    /// A chain of constants that each double the one before reaches a length
    /// no `usize` holds, which stays the largest one.
    #[test]
    fn a_string_of_saturated_length_overflows_its_recipe() {
        let longest = (0..80).fold(ConstantString::from("ab"), |text, _| text.concat(&text));
        assert_eq!(longest.utf16_len(), usize::MAX);
        let recipe = |constants: &[&ConstantString], others| Entry::Recipe {
            constants: constants.iter().copied().cloned().collect(),
            others,
        };
        let short = ConstantString::from("ab");
        assert!(recipe(&[&longest], 1).overflows());
        assert!(recipe(&[&short, &longest, &longest], 2).overflows());
        assert!(!recipe(&[&short], 1).overflows());
        assert!(Entry::Value(longest.clone()).is_rejected_by_gen());
        assert!(Entry::Argument(longest).overflows());
    }
}

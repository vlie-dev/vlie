// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constant expressions (JLS 15.29) whose place accepts a constant only,
//! or means something else for another value.
//!
//! Each operand of a constant expression is one, and so is the initializer of
//! a constant variable (JLS 4.12.4). So the search starts at the places that
//! ask for a constant and goes down to every expression that one depends on.

use std::cell::OnceCell;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use salsa::Database as _;
use vlie_hir_queries::{BinaryOp, BindingId, DefKind, Expr, ExprId, FunctionLoc, Stmt};
use vlie_name_resolution::constant::body_constants;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind::{self, *};
use vlie_type_model::constant::Constant;
use vlie_type_model::{PrimitiveType, Type, TypeKind};

use super::super::expression_site;
use crate::navigation::file_bodies;
use crate::refactor::change_signature::effects::tokens;

#[cfg(feature = "test-utils")]
thread_local! {
    /// The members searched for the constants they need.
    pub static SEARCHES: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// What the place of a constant expression asks of a variable for it. No
/// place asks it of another expression.
pub(super) enum Narrowing {
    /// An assignment context narrows the value (JLS 5.2), so the variable has
    /// the narrower type itself.
    To(PrimitiveType),
    /// The variable is a constant too.
    Constant,
}

/// The constants that the member around one expression needs, found when the
/// first constant of the member is asked about.
pub(in crate::refactor::extract) struct Constants<'db> {
    db: &'db VlieDatabase,
    file: SourceFile,
    node: SyntaxNode,
    needed: OnceCell<Exprs<'db>>,
}

type Exprs<'db> = FxHashSet<(FunctionLoc<'db>, ExprId<'db>)>;

impl<'db> Constants<'db> {
    pub(in crate::refactor::extract) fn around(
        db: &'db VlieDatabase,
        file: SourceFile,
        node: &SyntaxNode,
    ) -> Self {
        Self {
            db,
            file,
            node: node.clone(),
            needed: OnceCell::new(),
        }
    }

    /// What the place of `node`, in the same member, asks of a variable.
    pub(super) fn narrowing(&self, node: &SyntaxNode) -> Option<Narrowing> {
        let (func, expr) = expression_site(self.db, self.file, node)?;
        if !is_constant(self.db, func, expr) {
            return None;
        }
        let needed = self.needed.get_or_init(|| {
            let mut needed = Needed {
                db: self.db,
                file: self.file,
                exprs: FxHashSet::default(),
                pending: Vec::new(),
            };
            needed.collect(&self.node);
            needed.exprs
        });
        if needed.contains(&(func, expr)) {
            return Some(Narrowing::Constant);
        }
        narrowed_to(self.db, func, expr).map(Narrowing::To)
    }
}

/// The primitive type that the assignment of the constant `expr` narrows it
/// to.
fn narrowed_to<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
) -> Option<PrimitiveType> {
    let own = primitive(
        db,
        vlie_inference_bodies::inference(db, func)
            .expr_types
            .get(expr)?,
    )?;
    let target = vlie_inference_bodies::body_lowering_facts(db, func).assignment_target(expr)?;
    let target = primitive(db, target)?;
    narrows(own, target).then_some(target)
}

/// The primitive type a variable of type `ty` holds or boxes.
fn primitive(db: &dyn Db, ty: Type<'_>) -> Option<PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Primitive(primitive) => Some(*primitive),
        _ => {
            vlie_inference_bodies::boxed_primitive_of(db, crate::implementation::class_of(db, ty)?)
        }
    }
}

/// Whether an `own` constant is assigned to a `target` variable by narrowing.
fn narrows(own: PrimitiveType, target: PrimitiveType) -> bool {
    use PrimitiveType::{Byte, Char, Int, Short};
    matches!(
        (own, target),
        (Int, Byte | Short | Char) | (Short, Byte | Char) | (Char, Byte | Short) | (Byte, Char)
    )
}

/// The expressions of a method and of the classes in it that have to stay
/// constant.
struct Needed<'db> {
    db: &'db VlieDatabase,
    file: SourceFile,
    exprs: Exprs<'db>,
    /// Those whose operands aren't added yet.
    pending: Vec<(FunctionLoc<'db>, ExprId<'db>)>,
}

impl<'db> Needed<'db> {
    /// Add those of the member around `node`.
    fn collect(&mut self, node: &SyntaxNode) {
        #[cfg(feature = "test-utils")]
        SEARCHES.set(SEARCHES.get() + 1);
        let member = node
            .ancestors()
            .filter(|node| {
                matches!(
                    node.kind(),
                    METHOD_DECL | CONSTRUCTOR_DECL | INITIALIZER_BLOCK | FIELD_DECL
                )
            })
            .last();
        let Some(member) = member else {
            return;
        };
        self.labels_and_annotations(&member);
        let within = member.text_range();
        for func in file_bodies(self.db, self.file) {
            if within.contains(vlie_hir_queries::body_base_offset(self.db, func)) {
                self.db.unwind_if_revision_cancelled();
                self.body(func, &member);
            }
        }
        while let Some((func, expr)) = self.pending.pop() {
            for operand in operands(self.db, func, expr) {
                self.need(operand);
            }
        }
    }

    fn need(&mut self, constant: (FunctionLoc<'db>, ExprId<'db>)) {
        if self.exprs.insert(constant) {
            self.pending.push(constant);
        }
    }

    /// Add the local variables that a `case` label (JLS 14.11.1) or an
    /// annotation (JLS 9.7.1) names.
    fn labels_and_annotations(&mut self, member: &SyntaxNode) {
        let mut seen: FxHashSet<TextRange> = FxHashSet::default();
        for node in member.descendants() {
            let parts = match node.kind() {
                ANNOTATION => vec![node],
                SWITCH_CASE | SWITCH_RULE => label_parts(&node),
                _ => continue,
            };
            for name in parts.iter().flat_map(tokens) {
                if name.kind() == IDENT
                    && seen.insert(name.text_range())
                    && let Some(DefKind::Local {
                        body_owner,
                        binding,
                    }) =
                        crate::navigation::symbol_at(self.db, self.file, name.text_range().start())
                    && let Some(value) = initializer(self.db, body_owner, binding)
                    && is_constant(self.db, body_owner, value)
                {
                    self.need((body_owner, value));
                }
            }
        }
    }

    /// Add the constants of `func` that need to be one where they stand.
    fn body(&mut self, func: FunctionLoc<'db>, member: &SyntaxNode) {
        let db = self.db;
        let lowered = vlie_hir_queries::function_body(db, func);
        let base = vlie_hir_queries::body_base_offset(db, func);
        let constants = body_constants(db, func);
        let Some(root) = member.ancestors().last() else {
            return;
        };
        let assigns_late = assigns_late(db, func, member);
        let types = vlie_inference_bodies::inference(db, func);
        for (expr, kind) in lowered.body.exprs.iter() {
            self.operands_with_a_say(func, kind, &constants, assigns_late);
            let Some(value) = constants.get(expr) else {
                continue;
            };
            let place = lowered
                .source_map
                .expr_node(expr, &root, base)
                .and_then(|node| place(&node));
            let needed = match (place, value) {
                // Whether a loop ends decides which statements are reachable
                // (JLS 14.22).
                (Some(WHILE_STMT | DO_WHILE_STMT | FOR_STMT), Constant::Boolean(_)) => true,
                // A lambda converts what it returns as an assignment does,
                // and a constant variable can be a field of a local class.
                (Some(LAMBDA_EXPR), _) => types
                    .expr_types
                    .get(expr)
                    .and_then(|ty| primitive(db, ty))
                    .is_some_and(|own| {
                        matches!(
                            own,
                            PrimitiveType::Byte
                                | PrimitiveType::Short
                                | PrimitiveType::Char
                                | PrimitiveType::Int
                        )
                    }),
                (Some(FIELD_DECL), _) => true,
                _ => false,
            };
            if needed {
                self.need((func, expr));
            } else if narrowed_to(db, func, expr).is_some() {
                // The whole value can take the narrower type instead.
                for operand in operands(db, func, expr) {
                    self.need(operand);
                }
            }
        }
    }

    /// Add the constant operands of the expression `kind` that decide more
    /// than a value.
    fn operands_with_a_say(
        &mut self,
        func: FunctionLoc<'db>,
        kind: &Expr<'db>,
        constants: &vlie_name_resolution::constant::BodyConstants<'db>,
        assigns_late: bool,
    ) {
        let db = self.db;
        let boolean = |expr: ExprId<'db>| matches!(constants.get(expr), Some(Constant::Boolean(_)));
        match *kind {
            // Two equal string constants are one object (JLS 3.10.5), and a
            // string that code computes is another.
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Eq | BinaryOp::Ne,
            } => {
                for expr in [lhs, rhs] {
                    if matches!(constants.get(expr), Some(Constant::String(_))) {
                        for operand in operands(db, func, expr) {
                            self.need(operand);
                        }
                    }
                }
            }
            // A constant condition decides which variables are assigned after
            // it (JLS 16.1).
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::And | BinaryOp::Or,
            } if assigns_late => {
                for expr in [lhs, rhs].into_iter().filter(|&expr| boolean(expr)) {
                    self.need((func, expr));
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if assigns_late {
                    for expr in [Some(condition), Some(then_branch), else_branch]
                        .into_iter()
                        .flatten()
                        .filter(|&expr| boolean(expr))
                    {
                        self.need((func, expr));
                    }
                }
                if let Some(else_branch) = else_branch {
                    for (constant, other) in
                        [(then_branch, else_branch), (else_branch, then_branch)]
                    {
                        if self.is_narrowed_beside(func, constants, constant, other) {
                            self.need((func, constant));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether a conditional expression has the type of its operand `other`
    /// because its other operand is an `int` constant that fits it (JLS
    /// 15.25).
    fn is_narrowed_beside(
        &self,
        func: FunctionLoc<'db>,
        constants: &vlie_name_resolution::constant::BodyConstants<'db>,
        constant: ExprId<'db>,
        other: ExprId<'db>,
    ) -> bool {
        let Some(value @ Constant::Int(_)) = constants.get(constant) else {
            return false;
        };
        let types = vlie_inference_bodies::inference(self.db, func);
        types
            .expr_types
            .get(other)
            .and_then(|ty| primitive(self.db, ty))
            .is_some_and(|other| narrows(PrimitiveType::Int, other) && value.fits(other))
    }
}

/// The nodes of a `case` before its `:` or `->`.
fn label_parts(case: &SyntaxNode) -> Vec<SyntaxNode> {
    case.children_with_tokens()
        .take_while(|part| !matches!(part.kind(), COLON | ARROW))
        .filter_map(rowan::NodeOrToken::into_node)
        .collect()
}

/// The kind of the statement, declaration or lambda that takes the value of
/// `node`, a `return` in a lambda being the lambda itself.
fn place(node: &SyntaxNode) -> Option<SyntaxKind> {
    let parent = node
        .ancestors()
        .skip(1)
        .find(|parent| !matches!(parent.kind(), PAREN_EXPR | DECLARATOR))?;
    if parent.kind() != RETURN_STMT {
        return Some(parent.kind());
    }
    parent
        .ancestors()
        .map(|outer| outer.kind())
        .find(|kind| matches!(kind, METHOD_DECL | LAMBDA_EXPR))
}

/// Whether `func` has a variable that gets its value after its declaration, so
/// the compiler follows what each condition assigns.
fn assigns_late(db: &dyn Db, func: FunctionLoc<'_>, member: &SyntaxNode) -> bool {
    let lowered = vlie_hir_queries::function_body(db, func);
    let base = vlie_hir_queries::body_base_offset(db, func);
    let assigns_fields = member.descendants().any(|node| {
        matches!(node.kind(), CONSTRUCTOR_DECL | INITIALIZER_BLOCK)
            && node.text_range().contains_inclusive(base)
    });
    assigns_fields
        || lowered.body.stmts.iter().any(|(_, stmt)| {
            matches!(
                stmt,
                Stmt::Let {
                    initializer: None,
                    delegate: None,
                    ..
                }
            )
        })
}

/// What the constant `expr` of `func` depends on: its operands, or the
/// initializer of the variable it names.
fn operands<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
) -> Vec<(FunctionLoc<'db>, ExprId<'db>)> {
    let lowered = vlie_hir_queries::function_body(db, func);
    let (owner, binding) = match lowered.body.exprs[expr] {
        Expr::BinaryOp { lhs, rhs, .. } => return vec![(func, lhs), (func, rhs)],
        Expr::UnaryOp { expr, .. } | Expr::Cast { expr, .. } => return vec![(func, expr)],
        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => {
            return [Some(condition), Some(then_branch), else_branch]
                .into_iter()
                .flatten()
                .map(|expr| (func, expr))
                .collect();
        }
        Expr::LocalRef(binding) => (func, binding),
        Expr::Path(_) => {
            let resolved = vlie_inference_bodies::inference(db, func)
                .path_resolutions
                .get(expr)
                .map(|resolved| resolved.kind);
            match resolved {
                Some(DefKind::Local {
                    body_owner,
                    binding,
                }) => (body_owner, binding),
                _ => return Vec::new(),
            }
        }
        _ => return Vec::new(),
    };
    initializer(db, owner, binding)
        .map(|value| (owner, value))
        .into_iter()
        .collect()
}

fn initializer<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    binding: BindingId<'db>,
) -> Option<ExprId<'db>> {
    let lowered = vlie_hir_queries::function_body(db, func);
    let &stmt = lowered.body.local_declarations.get(binding)?;
    match lowered.body.stmts[stmt] {
        Stmt::Let { initializer, .. } => initializer,
        Stmt::Expr(_) => None,
    }
}

fn is_constant<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, expr: ExprId<'db>) -> bool {
    body_constants(db, func).get(expr).is_some()
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constant evaluator (JLS 15.29): which Java expressions are constant
//! expressions, and their values.
//!
//! It runs over HIR with name resolution and needs no type inference,
//! because a constant expression's type follows from its literals and the
//! declared types of the constant variables it reads (ADR-0389). Typing and
//! the flow graph both read it, so it lives here, below both.
//!
//! The `kotlin` module evaluates Kotlin's constant expressions, whose operators and
//! types differ. A constant field or `const val` of either language is a
//! constant in the other.

mod java;
mod kotlin;

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_constant_evaluation::java_conversions::{
    ConstType, assign, binary_operator, literal, unary_operator,
};
use vlie_hir_queries::{BindingId, BodyWithSourceMap, ExprId, FunctionLoc, function_body};
use vlie_item_tree::{MemberItem, TypeRef};
use vlie_salsa::{Db, DeclOrigin, Language, SourceFile, TypeId, WellKnownType};
use vlie_type_model::PrimitiveType;
use vlie_type_model::constant::Constant;

use crate::import_map::{FileImportMap, file_import_map};
use crate::resolve::ResolutionFacts;

use self::java::{ConstantFacts, Evaluator};

/// A statically written type, or a class's implicit dispatch receiver.
#[derive(Clone, Copy)]
pub enum WrittenContextType<'a, 'db> {
    /// A type with its own declaration's import and classifier scope.
    Written {
        /// The written type, including type arguments and nullability.
        type_ref: &'a TypeRef,
        /// The declaring file's imports.
        imports: &'a FileImportMap<'db>,
        /// The class whose lexical scope binds the written type.
        owner: Option<TypeId<'db>>,
    },
    /// The non-null class instance with its declared type parameters.
    Dispatch(TypeId<'db>),
}

/// Full declared-type compatibility, provided by the type-relations owner.
/// This port avoids making constant evaluation depend on body inference.
pub struct WrittenTypeRelations {
    /// Whether the source is a subtype of the target, if both resolve.
    pub is_subtype: for<'db> fn(
        &'db dyn Db,
        vlie_declaration_index::ClassViewKey<'db>,
        WrittenContextType<'_, 'db>,
        WrittenContextType<'_, 'db>,
    ) -> Option<bool>,
}

inventory::collect!(WrittenTypeRelations);

fn written_type_subtype<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    source: WrittenContextType<'_, 'db>,
    target: WrittenContextType<'_, 'db>,
) -> Option<bool> {
    static RELATIONS: std::sync::OnceLock<Option<&'static WrittenTypeRelations>> =
        std::sync::OnceLock::new();
    let relations = RELATIONS
        .get_or_init(|| inventory::iter::<WrittenTypeRelations>.into_iter().next())
        .as_ref()?;
    (relations.is_subtype)(db, view, source, target)
}

/// The constant value of each constant expression of one Java body.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BodyConstants<'db> {
    values: FxHashMap<ExprId<'db>, Constant>,
    /// The value of each constant variable the body declares, which a local
    /// or anonymous class declared in the body reads as a capture.
    locals: FxHashMap<BindingId<'db>, Constant>,
}

impl<'db> BodyConstants<'db> {
    /// The value of `expr`, or `None` when it isn't a constant expression.
    pub fn get(&self, expr: ExprId<'db>) -> Option<&Constant> {
        self.values.get(&expr)
    }

    /// The value of the local `binding` declares, or `None` when it isn't a
    /// constant variable (JLS 4.12.4).
    fn local(&self, binding: BindingId<'db>) -> Option<&Constant> {
        self.locals.get(&binding)
    }
}

/// The constant value of every constant expression in the Java body `func`;
/// empty for a body in another language.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is the HIR ids that key
// `BodyConstants`' maps (`ExprId`, `BindingId`, each a `la_arena::Idx<T>`), a
// foreign type Salsa does not implement the trait for, which the orphan rule
// keeps this crate from doing. An `Idx<T>` is a `u32` plus a
// `PhantomData<fn() -> T>` and holds no `T`, so it carries no
// database-lifetime borrow, and every value is an owned `Constant`.
#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub fn body_constants<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<BodyConstants<'db>> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return Arc::default();
    };
    if sf.language(db) != Language::Java {
        return Arc::default();
    }
    let bwsm = function_body(db, func);
    Arc::new(constants_of_body(db, func, &bwsm))
}

pub(crate) fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        body_constants::set_lru_capacity(db, cap);
    }
}

/// Whether `bwsm` has any conditional Java pattern introduction whose
/// resolution can depend on inferred switch selector types.
fn has_conditional_patterns(bwsm: &BodyWithSourceMap<'_>) -> bool {
    bwsm.scopes
        .iter()
        .any(|(_, scope)| scope.introduced_by.is_some())
}

/// The constant expressions of a Java body, with positions relative to
/// the declaration that `func` names.
fn constants_of_body<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
) -> BodyConstants<'db> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return BodyConstants::default();
    };
    let fim = file_import_map(db, sf);
    Evaluator::new(db, func, bwsm, &fim).all()
}

/// The constant expressions of a Java body, resolving names under `facts` so
/// pattern variables introduced after selector-enhanced switches shadow
/// constant fields of the same name (JLS 6.3.2, 14.11.2, 15.29).
pub fn constants_of_body_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    facts: &dyn ResolutionFacts<'db>,
) -> BodyConstants<'db> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return BodyConstants::default();
    };
    let fim = file_import_map(db, sf);
    Evaluator::with_facts(db, func, bwsm, &fim, ConstantFacts::Facts(facts)).all()
}

/// The constants in a synthesized Java field-initialization body. The
/// synthesized source map uses file offsets, while name resolution reads
/// the declaration scope of `func` in its own coordinates.
pub fn constants_of_file_positioned_body_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    scope_base: rowan::TextSize,
    facts: &dyn ResolutionFacts<'db>,
) -> BodyConstants<'db> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return BodyConstants::default();
    };
    let fim = file_import_map(db, sf);
    Evaluator::with_facts(db, func, bwsm, &fim, ConstantFacts::Facts(facts))
        .with_scope_base(scope_base)
        .all()
}

/// The constant values of `func`'s body `bwsm` under `facts`.
///
/// Reuses the Salsa-memoized [`body_constants`] query whenever `bwsm` has no
/// conditional pattern introductions (and `func` is outside any local or
/// anonymous class), avoiding recomputation while keeping `body_constants`
/// cycle-free below inference.
pub fn body_constants_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    facts: &dyn ResolutionFacts<'db>,
) -> Arc<BodyConstants<'db>> {
    if !has_conditional_patterns(bwsm) && func.inner_class(db).is_none() {
        return body_constants(db, func);
    }
    Arc::new(constants_of_body_with(db, func, bwsm, facts))
}

/// Evaluates the constant expressions of one Java body on demand, for a
/// caller that runs inside name resolution and so can't read
/// [`body_constants`]: that query resolves every name of the body, and a
/// name's scope can depend on whether a loop's condition is constant
/// (JLS 6.3.2, 14.22), so reading it from there would be a query cycle.
pub struct OnDemandConstants<'a, 'db>(Evaluator<'a, 'db>);

impl<'a, 'db> OnDemandConstants<'a, 'db> {
    pub(crate) fn with_switches(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
        is_enhanced: &'a dyn Fn(ExprId<'db>) -> bool,
    ) -> Self {
        Self(Evaluator::with_facts(
            db,
            func,
            bwsm,
            fim,
            ConstantFacts::Switches { func, is_enhanced },
        ))
    }

    /// Evaluate a body with the caller’s flow resolution facts.
    pub fn with_facts(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
        facts: &'a dyn ResolutionFacts<'db>,
    ) -> Self {
        Self(Evaluator::with_facts(
            db,
            func,
            bwsm,
            fim,
            ConstantFacts::Facts(facts),
        ))
    }

    /// The value of `expr`, or `None` when it isn't a constant expression.
    pub fn eval(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        self.0.eval(expr)
    }
}

/// The value of `expr` in the Java body `func`, when it is a constant
/// expression.
pub fn constant_value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
) -> Option<Constant> {
    body_constants(db, func).get(expr).cloned()
}

/// The value of `expr` in the Java body `func` under `facts`, using the
/// memoized [`body_constants`] query whenever `bwsm` has no conditional
/// pattern introductions and `func` is outside any local or anonymous class.
pub fn constant_value_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    fim: &FileImportMap<'db>,
    expr: ExprId<'db>,
    facts: &dyn ResolutionFacts<'db>,
) -> Option<Constant> {
    if !has_conditional_patterns(bwsm) && func.inner_class(db).is_none() {
        return constant_value(db, func, expr);
    }
    OnDemandConstants::with_facts(db, func, bwsm, fim, facts).eval(expr)
}

/// The value of `expr` in the Kotlin body `func`, when it is a constant
/// expression.
pub fn kotlin_constant_value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
) -> Option<Constant> {
    kotlin::value(db, func, expr)
}

/// [`kotlin_constant_value`] in a body the caller holds, such as the one
/// inference walks.
pub fn kotlin_constant_value_in<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    fim: &FileImportMap<'db>,
    expr: ExprId<'db>,
) -> Option<Constant> {
    kotlin::value_in(db, func, bwsm, fim, expr)
}

/// Evaluate the root of a detached Kotlin default lowered in `func`'s
/// declaration scope, using its parameter's expected type.
pub fn kotlin_default_value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    expected: &vlie_item_tree::TypeRef,
) -> Option<Constant> {
    kotlin::default_value(db, func, body, expected)
}

/// Whether a switch case's guard restricts the case under `facts`: a case
/// with a guard that is not the constant expression `true` (JLS 14.11.1). A
/// guard that is a compile-time `true` leaves the case unguarded for coverage
/// and dominance, so every such check shares this classification.
pub fn is_restricting_guard_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    fim: &FileImportMap<'db>,
    guard: Option<ExprId<'db>>,
    facts: &dyn ResolutionFacts<'db>,
) -> bool {
    guard.is_some_and(|g| {
        constant_value_with(db, func, bwsm, fim, g, facts) != Some(Constant::Boolean(true))
    })
}

fn field_constant_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&Option<Constant>>,
    _owner: TypeId<'db>,
    _member_index: u32,
) -> Option<Constant> {
    None
}

fn field_constant_cycle_recover<'db>(
    _db: &'db dyn Db,
    _cycle: &salsa::Cycle,
    _last: &Option<Constant>,
    _value: Option<Constant>,
    _owner: TypeId<'db>,
    _member_index: u32,
) -> Option<Constant> {
    None
}

/// The value of the field at `member_index` of `owner` when it is a constant
/// variable (JLS 4.12.4), as the analysis of file `from` lists `owner`'s
/// members: a classpath field reads the `ConstantValue` attribute of the
/// copy `from`'s compilation reads, whose members `member_index` counts
/// (ADR-0571), and a source field or `const val` when its initializer is a
/// constant expression, memoized per declared field. Java readers of Kotlin
/// unsigned properties get the signed JVM field value.
pub fn field_constant<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Constant> {
    match owner.origin(db) {
        DeclOrigin::Bytecode => {
            let decl = vlie_declaration_index::type_decl_from(db, from, owner);
            if db
                .lookup_file(from)
                .is_some_and(|file| file.language(db) != Language::Java)
            {
                decl.kotlin_member_constant(db, from, owner, member_index)
            } else {
                decl.member_constant(db, member_index)
            }
        }
        DeclOrigin::Source(file)
            if db
                .lookup_file(file)
                .is_some_and(|file| file.language(db) != Language::Java)
                && let Some(reader) = db.lookup_file(from)
                && reader.language(db) == Language::Java =>
        {
            // Fields moved to an outer class or facade keep their initializer
            // in the Kotlin declaration. Use that declaration as the memo key.
            let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
            let vlie_declaration_index::DeclaredMember::Member { owner, index } =
                vlie_declaration_index::declared_member(db, view, owner, member_index)
            else {
                return None;
            };
            let value = source_field_constant(db, owner, index)?;
            Some(match value {
                Constant::Unsigned(unsigned) => unsigned.jvm_value(),
                other => other,
            })
        }
        DeclOrigin::Source(_) | DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. } => {
            source_field_constant(db, owner, member_index)
        }
        _ => None,
    }
}

/// The value of the source field at `member_index` of `owner` when it is a
/// constant variable (JLS 4.12.4): `final`, of primitive or `String` type,
/// and initialized by a constant expression, typed as the field is declared.
/// It reads the declarations every reader takes, so a field a processor
/// plugin adds is constant with the value the plugin gives it (ADR-0701).
/// Fields whose initializers read each other in a loop recover as not
/// constant. A Kotlin property is one when it is a `const val`.
#[salsa::tracked(
    returns(clone),
    cycle_fn = field_constant_cycle_recover,
    cycle_initial = field_constant_cycle_initial
)]
fn source_field_constant<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Constant> {
    match owner.origin(db) {
        DeclOrigin::Source(file) => {
            let sf = db.lookup_file(file)?;
            if sf.language(db) != Language::Java {
                return kotlin::property(db, file, owner, member_index);
            }
            let declarations = vlie_extension_declarations::extensions::java_declarations(db, sf);
            let tree = &declarations.tree;
            let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
            let class = vlie_declaration_index::navigate_class_item(tree, &loc)?;
            let MemberItem::Field(field) = class.members.get(member_index as usize)? else {
                return None;
            };
            let added = declarations.synthetic(&loc, member_index);
            // An interface's fields are implicitly `final` (JLS 9.3).
            let is_final = field.modifiers.contains(vlie_item_tree::Modifiers::FINAL)
                || matches!(
                    class.kind,
                    vlie_item_tree::ClassKind::Interface
                        | vlie_item_tree::ClassKind::AnnotationDecl
                );
            if !is_final {
                return None;
            }
            let func = FunctionLoc::of_member(db, file, loc, member_index);
            let declared = field_type(db, sf, func, &field.type_ref)?;
            // A plugin's field has no initializer of its own: its declaration
            // stands at its cause's, whose initializer isn't its value.
            if let Some(added) = added {
                return assign(added.constant.clone()?, declared);
            }
            let init = function_body(db, func).body.body_expr?;
            assign(constant_value(db, func, init)?, declared)
        }
        DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. } => {
            let (declaring_func, class_index) = vlie_hir_queries::declaring_body(db, owner)?;
            let sf = db.lookup_file(declaring_func.file(db))?;
            if sf.language(db) != Language::Java {
                return None;
            }
            let members = vlie_hir_queries::local_or_anon_members(db, owner)?;
            let MemberItem::Field(field) = members.get(member_index as usize)? else {
                return None;
            };
            let ordinal = members[..member_index as usize]
                .iter()
                .filter(|member| matches!(member, MemberItem::Field(f) if f.name == field.name))
                .count();
            let is_interface = matches!(owner.origin(db), DeclOrigin::Local { .. })
                && vlie_hir_queries::local_class_item(db, owner).is_some_and(|c| {
                    matches!(
                        c.kind,
                        vlie_item_tree::ClassKind::Interface
                            | vlie_item_tree::ClassKind::AnnotationDecl
                    )
                });
            let is_final =
                field.modifiers.contains(vlie_item_tree::Modifiers::FINAL) || is_interface;
            if !is_final {
                return None;
            }
            let parent = function_body(db, declaring_func);
            let (class, fields) = match owner.origin(db) {
                DeclOrigin::Anonymous { .. } => (
                    vlie_hir_queries::InnerClass::Anonymous(class_index),
                    &parent
                        .body
                        .anonymous_classes
                        .get(class_index as usize)?
                        .bodies
                        .fields,
                ),
                DeclOrigin::Local { .. } => (
                    vlie_hir_queries::InnerClass::Local(class_index),
                    &parent
                        .body
                        .local_classes
                        .get(class_index as usize)?
                        .bodies
                        .fields,
                ),
                _ => return None,
            };
            let field_idx = fields
                .iter()
                .enumerate()
                .filter(|(_, f)| {
                    f.cst_ptr.kind() != vlie_syntax_kind::SyntaxKind::ENUM_CONSTANT
                        && f.name.as_str() == field.name.as_str()
                })
                .nth(ordinal)?
                .0;
            let func = declaring_func.child(
                db,
                vlie_hir_queries::InnerStep {
                    class,
                    member: vlie_hir_queries::InnerMember::Field(field_idx as u32),
                },
            );
            let declared = field_type(db, sf, func, &field.type_ref)?;
            let init = function_body(db, func).body.body_expr?;
            assign(constant_value(db, func, init)?, declared)
        }
        _ => None,
    }
}

/// The type of the Java field whose initializer is `func`, where a class its
/// own class declares or inherits goes before one of the file.
fn field_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    func: FunctionLoc<'db>,
    ty: &TypeRef,
) -> Option<ConstType> {
    let fim = file_import_map(db, file);
    const_type(db, ty, |ty| {
        crate::hierarchy::class_in_expression(db, &fim, func, None, ty)
    })
}

/// The type a constant of the written type `ty` has, whose class `named`
/// finds.
fn const_type<'db>(
    db: &'db dyn Db,
    ty: &TypeRef,
    named: impl FnOnce(&TypeRef) -> Option<TypeId<'db>>,
) -> Option<ConstType> {
    use vlie_item_tree::PrimitiveType as D;
    match ty.unannotated() {
        TypeRef::Primitive(p) => Some(ConstType::Primitive(match p {
            D::Boolean => PrimitiveType::Boolean,
            D::Byte => PrimitiveType::Byte,
            D::Short => PrimitiveType::Short,
            D::Char => PrimitiveType::Char,
            D::Int => PrimitiveType::Int,
            D::Long => PrimitiveType::Long,
            D::Float => PrimitiveType::Float,
            D::Double => PrimitiveType::Double,
            D::Void => return None,
        })),
        TypeRef::Named { .. } => named(ty)?
            .is(db, WellKnownType::JavaLangString)
            .then_some(ConstType::String),
        _ => None,
    }
}

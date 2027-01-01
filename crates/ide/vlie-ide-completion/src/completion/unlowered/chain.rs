// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Names and member accesses of the structural fallback (REQ-8758): what a
//! receiver such as `timer`, `holder.timer` or `java.util` stands for when
//! the qualified `this`, `super` or class literal the next line begins took
//! it as its qualifier, which lowering keeps as text.
//!
//! The chain is read one name at a time from its first, so its length
//! costs no recursion (REQ-9889): the first name in the scopes in force
//! where it stands, then each further name as a field, property or enum
//! constant of the value so far, read as a member of the value's type so
//! that a type argument replaces the type variable it declares
//! (`box.value` on a `Box<Timer>` is a `Timer`), or as a member type or
//! package after a type or package.

use rowan::TextRange;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{BindingId, FunctionLoc, ScopeIdx};
use vlie_item_tree::{MemberItem, Name};
use vlie_name_resolution::{Namespace, ResolvedName};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

use super::{Receiver, named_type, unlowered_super_type, unlowered_this_type};
use crate::completion::declared_class;
use crate::implementation::{class_of, member_supertypes};
use crate::navigation::type_decl;

/// What the names of a chain read so far stand for.
enum Step<'db> {
    /// A value of this type.
    Value(Type<'db>),
    /// A Java array value whose element type its declaration writes.
    Array,
    /// The type the names name, whose static members and member types
    /// follow.
    Type(TypeId<'db>),
    /// The package the names name.
    Package,
}

/// What a name stands for in the scopes in force where it is written.
enum Lookup<'db> {
    Found(Step<'db>),
    /// A value whose type is unknown, after which nothing can be offered
    /// (REQ-9330).
    UnknownType,
    /// No value in force there.
    NotFound,
}

/// Whether `kind` is a member access, `base.name`.
fn is_member_access(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
    )
}

/// What `receiver`, a name or a member access no body lowered, stands for:
/// a value's class, an array, a type or a package; `None` when it is a
/// value of unknown type, or stands for nothing.
pub(super) fn chain_receiver<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    bodies: &[FunctionLoc<'db>],
    kotlin: bool,
) -> Option<Receiver<'db>> {
    // `base.a.b` as its base and the names `a`, `b` selected from it.
    let mut names = Vec::new();
    let mut base = receiver.clone();
    while is_member_access(base.kind()) {
        names.push(accessed_name(&base)?);
        base = access_base(&base)?;
    }
    names.reverse();

    let (mut step, mut path) = match base.kind() {
        SyntaxKind::THIS_EXPR | SyntaxKind::KT_THIS_EXPR => {
            let core = core_range(&base);
            let tid = unlowered_this_type(db, file, &base, core, bodies)?;
            (Step::Value(class_type(db, tid)), Vec::new())
        }
        SyntaxKind::SUPER_EXPR | SyntaxKind::KT_SUPER_EXPR => {
            let core = core_range(&base);
            let tid = unlowered_super_type(db, file, &base, core, bodies)?;
            (Step::Value(class_type(db, tid)), Vec::new())
        }
        SyntaxKind::NAME_EXPR | SyntaxKind::KT_NAME_EXPR => {
            let segments = crate::navigation::name_segments(&base);
            let [segment] = segments.as_slice() else {
                return None;
            };
            let segment = segment.clone();
            let step = match name_value(db, file, &segment, bodies, kotlin) {
                Lookup::Found(step) => step,
                Lookup::UnknownType => return None,
                Lookup::NotFound => match named_type(db, file, std::slice::from_ref(&segment)) {
                    Some(tid) => Step::Type(tid),
                    None if vlie_declaration_index::package_exists(
                        db,
                        file.language(db),
                        segment.text(),
                    ) =>
                    {
                        Step::Package
                    }
                    None => return None,
                },
            };
            (step, vec![segment])
        }
        _ => return None,
    };

    let imports = vlie_name_resolution::file_import_map(db, file);
    for name in names {
        path.push(name.clone());
        step = match step {
            Step::Value(ty) => {
                let (declarer, index) = named_field(db, file, class_of(db, ty)?, name.text())?;
                let receiver = match ty.capture_upper_bound(db).kind(db) {
                    TypeKind::Applied { .. } => ty.capture_upper_bound(db),
                    _ => class_type(db, class_of(db, ty)?),
                };
                Step::Value(vlie_inference_bodies::member_field_type(
                    db, &imports, receiver, declarer, index,
                )?)
            }
            // An array's own field, `length`, is an `int`, which has no
            // members.
            Step::Array => return None,
            Step::Type(tid) => match named_field(db, file, tid, name.text()) {
                Some((declarer, index)) => Step::Value(vlie_inference_bodies::member_field_type(
                    db,
                    &imports,
                    class_type(db, tid),
                    declarer,
                    index,
                )?),
                None => Step::Type(named_type(db, file, &path)?),
            },
            Step::Package => match named_type(db, file, &path) {
                Some(tid) => Step::Type(tid),
                None if vlie_declaration_index::package_exists(
                    db,
                    file.language(db),
                    &dotted(&path),
                ) =>
                {
                    Step::Package
                }
                None => return None,
            },
        };
    }

    match step {
        Step::Value(ty) => {
            if !kotlin && matches!(ty.capture_upper_bound(db).kind(db), TypeKind::Array(_)) {
                Some(Receiver::Array)
            } else {
                class_of(db, ty).map(Receiver::Value)
            }
        }
        Step::Array => Some(Receiver::Array),
        Step::Type(tid) => Some(Receiver::Type(tid)),
        Step::Package => Some(Receiver::Package),
    }
}

/// The range of `node` without the trivia before it.
fn core_range(node: &SyntaxNode) -> TextRange {
    let start = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map_or(node.text_range().start(), |t| t.text_range().start());
    TextRange::new(start, node.text_range().end())
}

/// `segments` joined by dots.
fn dotted(segments: &[SyntaxToken]) -> String {
    segments
        .iter()
        .map(SyntaxToken::text)
        .collect::<Vec<_>>()
        .join(".")
}

/// The type of a value of the class `tid`, with no type arguments.
fn class_type<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Whether `kind` is a node that holds just the identifier of a name.
fn is_name_node(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::NAME_REF | SyntaxKind::KT_NAME_REF)
}

/// The expression a member access selects from: its first node that isn't
/// the selected name.
fn access_base(access: &SyntaxNode) -> Option<SyntaxNode> {
    access.children().find(|child| !is_name_node(child.kind()))
}

/// The name a member access selects: the identifier of its last name node,
/// or a bare identifier token among its own.
fn accessed_name(access: &SyntaxNode) -> Option<SyntaxToken> {
    let identifier = |node: &SyntaxNode| {
        node.children_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(|token| token.kind() == SyntaxKind::IDENT)
            .last()
    };
    access
        .children()
        .filter(|child| is_name_node(child.kind()))
        .last()
        .and_then(|name| identifier(&name))
        .or_else(|| identifier(access))
}

/// The function body and scope of the innermost lowered expression that
/// covers `core`: the names in force where an unlowered expression stands.
fn enclosing_scope<'db>(
    db: &'db dyn Db,
    bodies: &[FunctionLoc<'db>],
    core: TextRange,
) -> Option<(FunctionLoc<'db>, ScopeIdx<'db>)> {
    let mut best: Option<(rowan::TextSize, FunctionLoc<'db>, ScopeIdx<'db>)> = None;
    for &func in bodies {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        for (ptr, expr) in body.source_map.expr_sources() {
            let len = ptr.file_range(body_base).len();
            if !ptr.file_range(body_base).contains_range(core)
                || best.is_some_and(|(best_len, ..)| best_len <= len)
            {
                continue;
            }
            if let Some(&scope) = body.scopes.expr_scopes.get(expr) {
                best = Some((len, func, scope));
            }
        }
    }
    best.map(|(_, func, scope)| (func, scope))
}

/// What the simple name `segment` stands for as a variable, resolved in the
/// scopes in force where it stands: a local, a parameter, or a field,
/// property or enum constant of an enclosing class, as name resolution
/// finds it (JLS 6.4, 6.3).
fn name_value<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    segment: &SyntaxToken,
    bodies: &[FunctionLoc<'db>],
    kotlin: bool,
) -> Lookup<'db> {
    let Some((func, scope)) = enclosing_scope(db, bodies, segment.text_range()) else {
        return Lookup::NotFound;
    };
    let body = vlie_hir_queries::function_body(db, func);
    let imports = vlie_name_resolution::file_import_map(db, file);
    // The segment is read, not called, so Kotlin takes no function for it.
    let resolved = if kotlin {
        vlie_name_resolution::resolve_kotlin_variable_in_body(
            db,
            &imports,
            func,
            &body,
            scope,
            segment.text(),
            &vlie_inference_bodies::InferredFacts,
        )
    } else {
        vlie_name_resolution::resolve_name_in_body(
            db,
            &imports,
            func,
            &body,
            scope,
            segment.text(),
            Namespace::Value,
            &vlie_inference_bodies::InferredFacts,
        )
    };
    match resolved
        .iter()
        .find(|name| !matches!(name, ResolvedName::Error))
    {
        Some(&ResolvedName::Local(binding)) => {
            binding_value(db, file, segment, func, binding, kotlin)
        }
        Some(&ResolvedName::Captured { owner, binding }) => {
            binding_value(db, file, segment, owner, binding, kotlin)
        }
        Some(&ResolvedName::Member {
            owner,
            member_index,
        }) => match vlie_inference_bodies::member_field_type(
            db,
            &imports,
            class_type(db, owner),
            owner,
            member_index,
        ) {
            Some(ty) => Lookup::Found(Step::Value(ty)),
            None => Lookup::UnknownType,
        },
        _ => Lookup::NotFound,
    }
}

/// What the local or parameter `binding` of `func` stands for: its inferred
/// type, or the type its declaration writes.
fn binding_value<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    segment: &SyntaxToken,
    func: FunctionLoc<'db>,
    binding: BindingId<'db>,
    kotlin: bool,
) -> Lookup<'db> {
    let inference = vlie_inference_bodies::inference(db, func);
    if let Some(&ty) = inference.binding_types.get(binding)
        && (class_of(db, ty).is_some()
            || matches!(ty.capture_upper_bound(db).kind(db), TypeKind::Array(_)))
    {
        return Lookup::Found(Step::Value(ty));
    }
    let Some(root) = segment.parent_ancestors().last() else {
        return Lookup::UnknownType;
    };
    let body = vlie_hir_queries::function_body(db, func);
    let node = match body.source_map.binding_source(binding) {
        Some(Some(ptr)) => ptr.node_in_file(&root, vlie_hir_queries::body_base_offset(db, func)),
        _ => body
            .source_map
            .binding_name_range_at(binding, vlie_hir_queries::body_base_offset(db, func))
            .and_then(|name| match root.covering_element(name) {
                rowan::NodeOrToken::Node(node) => Some(node),
                rowan::NodeOrToken::Token(token) => token.parent(),
            }),
    };
    let Some(node) = node else {
        return Lookup::UnknownType;
    };
    let has_array =
        |decl: &SyntaxNode| !kotlin && decl.children().any(|c| c.kind() == SyntaxKind::ARRAY_TYPE);
    if has_array(&node) || node.parent().as_ref().is_some_and(has_array) {
        return Lookup::Found(Step::Array);
    }
    let declared = declared_class(db, file, &node).or_else(|| {
        node.parent()
            .and_then(|statement| declared_class(db, file, &statement))
    });
    match declared {
        Some(tid) => Lookup::Found(Step::Value(class_type(db, tid))),
        _ => Lookup::UnknownType,
    }
}

/// The field, property or enum constant `name` that `owner` or one of its
/// supertypes declares, the class's own first: its declaring class and its
/// index there.
fn named_field<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    owner: TypeId<'db>,
    name: &str,
) -> Option<(TypeId<'db>, u32)> {
    let view = crate::navigation::view_of(db, file);
    let member_name = Name::new(name);
    std::iter::once(owner)
        .chain(member_supertypes(db, view, owner))
        .find_map(|tid| {
            let index = if matches!(
                tid.origin(db),
                DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            ) {
                vlie_hir_queries::local_or_anon_members(db, tid).and_then(|items| {
                    items.iter().position(|item| match item {
                        MemberItem::EnumConstant(c) => c.name.as_str() == name,
                        MemberItem::Field(f) => f.name.as_str() == name,
                        MemberItem::Property(p) => p.name.as_str() == name,
                        _ => false,
                    })
                })
            } else {
                type_decl(db, view, tid)
                    .members_by_name(db, &member_name)
                    .iter()
                    .find(|member| {
                        matches!(
                            member.kind,
                            MemberDeclKind::EnumConstant
                                | MemberDeclKind::Field { .. }
                                | MemberDeclKind::Property { .. }
                        )
                    })
                    .map(|member| member.member_index as usize)
            };
            Some((tid, u32::try_from(index?).ok()?))
        })
}

#[cfg(test)]
mod tests {
    use rowan::TextSize;
    use vlie_salsa::TestDb;

    use super::super::test_support::{Typing, type_at};
    use crate::completion::tests::labels;
    use crate::completion::{Completions, completion};

    /// REQ-9716: a segment a statement merged into is read, not called, so
    /// `filters.` offers the members of the property's type though the
    /// class declares a function `filters`.
    #[test]
    fn a_kotlin_segment_beside_a_function_of_its_name_reads_the_property() {
        let text = "\
class Box { fun record() {} }
val filters: Box = Box()
class Tracker {
    fun filters() {}
    fun reset() {}
    fun f() {
        /*SITE*/
        this.reset()
    }
}
";
        for typing in [Typing::PerKeystroke, Typing::SingleEdit] {
            let mut db = TestDb::new();
            let file = db.add_kotlin(text).0;
            db.seal_workspace();
            let at = type_at(&mut db, file, "/*SITE*/", "\n        filters.", typing);
            let found = completion(db.db(), file, at);
            let names = labels(&found);
            assert!(names.contains(&"record"), "{typing:?}: {names:?}");
        }
    }

    /// A field chain before `this.reset()` the way it is typed: per
    /// keystroke and in one edit, the completions at its end for each.
    fn typed_before_this(text: &str, typed: &str) -> Vec<(Typing, Completions)> {
        [Typing::PerKeystroke, Typing::SingleEdit]
            .into_iter()
            .map(|typing| {
                let mut db = TestDb::new();
                let file = db.add_java(text).0;
                db.seal_workspace();
                let at = type_at(
                    &mut db,
                    file,
                    "/*SITE*/",
                    &format!("\n        {typed}"),
                    typing,
                );
                (typing, completion(db.db(), file, at))
            })
            .collect()
    }

    /// REQ-8758 and REQ-8773: a field access before the `this` the next
    /// statement begins, `this.timer.` then `this.reset()`, offers the
    /// members of the field's type, found by the field chain, and no type
    /// name, and an unknown member offers nothing.
    #[test]
    fn a_field_chain_before_a_merged_this_offers_the_members_of_its_type() {
        let tracker = "\
class PoolEntry {}
class Timer { int count; void record(long amount) {} }
class Holder { Timer timer; }
class Tracker {
    private final Timer timer = new Timer();
    private final Holder holder = new Holder();
    void reset() {}
    void f() {
        /*SITE*/
        this.reset();
    }
}
";
        for typed in [
            "this.timer.",
            "this.holder.timer.",
            "holder.timer.",
            "timer.",
            "this.holder.timer.re",
        ] {
            for (typing, found) in typed_before_this(tracker, typed) {
                let names = labels(&found);
                let label = format!("{typing:?} {typed}");
                assert!(names.contains(&"record"), "{label}: {names:?}");
                for forbidden in ["Timer", "PoolEntry", "Holder", "reset", "timer", "holder"] {
                    let allowed = typed.ends_with("re") && forbidden == "reset";
                    assert!(
                        allowed || !names.contains(&forbidden),
                        "{label}: unexpected {forbidden} in {names:?}"
                    );
                }
            }
        }
        for typed in ["this.missing.", "holder.missing."] {
            for (typing, found) in typed_before_this(tracker, typed) {
                assert_eq!(labels(&found), Vec::<&str>::new(), "{typing:?} {typed}");
            }
        }
    }

    /// REQ-8758 and REQ-8773: a call before `this.reset()` stays the
    /// receiver of a member access whose name is missing, so `getTimer().`
    /// offers the members of the type it returns, and a field read on a
    /// parameterized type has the type argument for its type variable:
    /// `box.value.` on a `Box<Timer>` offers the members of `Timer`, after a
    /// call, a field, a local and a name chain alike.
    #[test]
    fn a_call_or_a_generic_field_before_a_merged_this_offers_the_members_of_its_type() {
        let tracker = "\
class Timer { void record(long amount) {} }
class Box<T> { T value; Box<T> self; }
class Tracker {
    private final Box<Timer> box = new Box<>();
    Timer getTimer() { return null; }
    Box<Timer> getBox() { return box; }
    void reset() {}
    void f(Box<Timer> param) {
        Box<Timer> local = box;
        /*SITE*/
        this.reset();
    }
}
";
        for typed in [
            "getTimer().",
            "getBox().value.",
            "this.box.value.",
            "box.value.",
            "box.self.value.",
            "local.value.",
            "param.self.value.",
        ] {
            for (typing, found) in typed_before_this(tracker, typed) {
                let names = labels(&found);
                let label = format!("{typing:?} {typed}");
                assert!(names.contains(&"record"), "{label}: {names:?}");
                for forbidden in ["Timer", "Box", "getTimer", "reset", "value"] {
                    assert!(
                        !names.contains(&forbidden),
                        "{label}: unexpected {forbidden} in {names:?}"
                    );
                }
            }
        }
    }

    /// REQ-9716 and REQ-8758: a Kotlin field whose type its value gives has
    /// that type in a field chain, a generic superclass's type variable
    /// taking the subclass's argument, or erased for a raw superclass.
    #[test]
    fn an_inherited_kotlin_field_of_inferred_type_takes_the_superclass_argument() {
        let kotlin = "class Timer { fun record() {} }
open class Base<T>(value: T) { @JvmField val field = value }";
        let java = "\
class Child extends Base<Timer> { Child() { super(null); } }
class Raw extends Base { Raw() { super(null); } }
class Tracker {
    Child child;
    Raw raw;
    void reset() {}
    void f() {
        /*SITE*/
        this.reset();
    }
}
";
        let after = |chain: &str| {
            let text = java.replace("/*SITE*/", chain);
            let mut db = TestDb::new();
            db.add_kotlin(kotlin);
            let file = db.add_java(&text).0;
            db.seal_workspace();
            let at = text.find(chain).unwrap() + chain.len();
            let found = completion(db.db(), file, TextSize::from(at as u32));
            labels(&found)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let names = after("child.field.");
        assert!(names.iter().any(|n| n == "record"), "{names:?}");
        // A raw superclass erases the field to `Object`.
        let names = after("raw.field.");
        assert!(!names.iter().any(|n| n == "record"), "{names:?}");
    }

    /// The labels completion offers at the end of `chain`, written on the
    /// line before `this.reset()`, on a thread with a stack of
    /// `stack_bytes`.
    fn completions_after_chain(chain: String, stack_bytes: usize) -> Vec<String> {
        std::thread::Builder::new()
            .stack_size(stack_bytes)
            .spawn(move || {
                let text = format!(
                    "class Node {{ Node next; void visit() {{}} }}
class Tracker {{
    Node next;
    void reset() {{}}
    void f() {{
        {chain}
        this.reset();
    }}
}}
"
                );
                let mut db = TestDb::new();
                let file = db.add_java(&text).0;
                db.seal_workspace();
                let at = text.find(&chain).unwrap() + chain.len();
                let found = completion(db.db(), file, TextSize::from(at as u32));
                labels(&found).into_iter().map(str::to_owned).collect()
            })
            .unwrap()
            .join()
            .unwrap()
    }

    /// REQ-9889 and REQ-8773: a field chain longer than the recursion budget
    /// before `this.reset()` completes without overflowing the stack. The
    /// name chain `next.next.….next.`, which the qualified `this` keeps as
    /// text, is read one name at a time on a thread with the platform's
    /// default stack and offers the members of its type; the chain
    /// `this.next.….next.`, a member access lowering reads, completes on
    /// an analysis thread's stack, which its lowering's budget is sized
    /// for, and offers no type name.
    #[test]
    fn a_long_field_chain_before_a_merged_this_completes_without_recursion() {
        const LINKS: usize = 2 * vlie_runtime::depth::MAX_DEPTH as usize;
        const PLATFORM_DEFAULT_STACK: usize = 2 * 1024 * 1024;
        let links = ".next".repeat(LINKS);

        let names = completions_after_chain(format!("next{links}."), PLATFORM_DEFAULT_STACK);
        assert!(names.iter().any(|n| n == "visit"), "name chain: {names:?}");
        assert!(
            !names.iter().any(|n| n == "Node" || n == "Tracker"),
            "name chain: {names:?}"
        );

        let names =
            completions_after_chain(format!("this{links}."), vlie_runtime::depth::stack_size());
        assert!(
            !names.iter().any(|n| n == "Node" || n == "Tracker"),
            "this chain: {names:?}"
        );
    }

    /// REQ-2544 and REQ-8773: a pattern variable is the receiver only where
    /// its check is statically known to be true, so `x.` after an `if` that
    /// declares it for the true branch alone finds the field `x`, and after
    /// one that leaves the method when the check fails finds the binding.
    #[test]
    fn a_pattern_binding_is_the_receiver_only_where_it_is_in_scope() {
        let text = "\
class A { void aOp() {} }
class B { void bOp() {} }
class T {
    B x;
    void reset() {}
    void inTrueBranchOnly(Object o) {
        if (o instanceof A x) { }
        x.
        this.reset();
    }
    void afterAnExitingNegation(Object o) {
        if (!(o instanceof A x)) { return; }
        x.
        this.reset();
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let after = |anchor: &str| {
            let base = text.find(anchor).unwrap();
            let dot = base + text[base..].find("x.\n").unwrap() + "x.".len();
            TextSize::from(dot as u32)
        };

        let field = completion(db.db(), file, after("inTrueBranchOnly"));
        let names = labels(&field);
        assert!(names.contains(&"bOp"), "field x: {names:?}");
        assert!(!names.contains(&"aOp"), "field x: {names:?}");

        let binding = completion(db.db(), file, after("afterAnExitingNegation"));
        let names = labels(&binding);
        assert!(names.contains(&"aOp"), "binding x: {names:?}");
        assert!(!names.contains(&"bOp"), "binding x: {names:?}");
    }

    /// JLS 6.3.2, 14.11.2, 14.22: a pattern binding introduced by an `if` whose
    /// abrupt branch ends in an enhanced switch over a sealed interface is
    /// offered by bare completion and resolves as a receiver, and editing the
    /// switch to complete normally immediately removes the binding.
    #[test]
    fn pattern_binding_after_exhaustive_switch_completes_and_updates_on_edit() {
        let exhaustive = "\
sealed interface S permits E {}
enum E implements S { A, B }
class A { void aOp() {} }
class B { void bOp() {} }
class T {
    B shadowed;
    void reset() {}
    void bare(S s, Object o) {
        if (!(o instanceof A introduced)) {
            switch (s) {
                case E.A -> throw new RuntimeException();
                case E.B -> throw new RuntimeException();
            }
        }
        int
    }
    void receiver(S s, Object o) {
        if (!(o instanceof A shadowed)) {
            switch (s) {
                case E.A -> throw new RuntimeException();
                case E.B -> throw new RuntimeException();
            }
        }
        shadowed.
        this.reset();
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(exhaustive).0;
        db.seal_workspace();

        let bare_at = |text: &str| {
            let base = text.find("void bare").unwrap();
            let pos = base + text[base..].find("        int\n").unwrap() + "        int".len();
            TextSize::from(pos as u32)
        };
        let recv_at = |text: &str| {
            let base = text.find("void receiver").unwrap();
            let pos = base + text[base..].find("shadowed.\n").unwrap() + "shadowed.".len();
            TextSize::from(pos as u32)
        };

        let found_bare = completion(db.db(), file, bare_at(exhaustive));
        assert!(
            labels(&found_bare).contains(&"introduced"),
            "exhaustive switch must introduce `introduced`: {:?}",
            labels(&found_bare)
        );
        let found_recv = completion(db.db(), file, recv_at(exhaustive));
        let recv_names = labels(&found_recv);
        assert!(
            recv_names.contains(&"aOp"),
            "shadowed binding: {recv_names:?}"
        );
        assert!(
            !recv_names.contains(&"bOp"),
            "shadowed binding: {recv_names:?}"
        );

        // Edit the switch so one arm completes normally: the pattern binding
        // must disappear immediately without stale memos.
        let completing = exhaustive.replace(
            "case E.B -> throw new RuntimeException();",
            "case E.B -> {}",
        );
        db.set_file_text(file, &completing);

        let found_bare_after = completion(db.db(), file, bare_at(&completing));
        assert!(
            !labels(&found_bare_after).contains(&"introduced"),
            "completing switch must not introduce `introduced`: {:?}",
            labels(&found_bare_after)
        );
        let found_recv_after = completion(db.db(), file, recv_at(&completing));
        let recv_after = labels(&found_recv_after);
        assert!(
            recv_after.contains(&"bOp"),
            "field fallback: {recv_after:?}"
        );
        assert!(
            !recv_after.contains(&"aOp"),
            "field fallback: {recv_after:?}"
        );
    }

    /// JLS 6.3.2, 14.11.2, 14.22: changing the return type of a helper method
    /// that produces a switch selector between a sealed interface and an enum
    /// flips pattern introduction in an unchanged calling method for both name
    /// resolution and completion.
    #[test]
    fn pattern_binding_after_exhaustive_switch_tracks_selector_return_type_edits() {
        let base = |ret_type: &str| {
            format!(
                "\
sealed interface S permits E {{}}
enum E implements S {{ A, B }}
class A {{ void aOp() {{}} }}
class B {{ void bOp() {{}} }}
class T {{
    B shadowed;
    static {ret_type} selector() {{ return null; }}
    void reset() {{}}
    void resolveCheck(Object o) {{
        if (!(o instanceof A shadowed)) {{
            switch (selector()) {{
                case E.A -> throw new RuntimeException();
                case E.B -> throw new RuntimeException();
            }}
        }}
        Object x = shadowed;
    }}
    void use(Object o) {{
        if (!(o instanceof A shadowed)) {{
            switch (selector()) {{
                case E.A -> throw new RuntimeException();
                case E.B -> throw new RuntimeException();
            }}
        }}
        shadowed.
        this.reset();
    }}
    void bare(Object o) {{
        if (!(o instanceof A introduced)) {{
            switch (selector()) {{
                case E.A -> throw new RuntimeException();
                case E.B -> throw new RuntimeException();
            }}
        }}
        int
    }}
}}
"
            )
        };

        let sealed_src = base("S");
        let enum_src = base("E");
        let mut db = TestDb::new();
        let file = db.add_java(&sealed_src).0;
        db.seal_workspace();

        let assert_state = |db: &TestDb, text: &str, expected_introduced: bool, label: &str| {
            let d = db.db();
            let funcs = vlie_hir_queries::file_functions(d, file);
            let fim = vlie_name_resolution::file_import_map(d, file);

            // Check direct name resolution in `resolveCheck` at the `shadowed` expression.
            let (resolve_func, resolve_body, shadowed_scope) = funcs
                .iter()
                .copied()
                .find_map(|f| {
                    let body = vlie_hir_queries::function_body(d, f);
                    let scope = body.body.exprs.iter().find_map(|(id, expr)| match expr {
                        vlie_hir_queries::Expr::Path(p)
                            if p.segments.as_ref() == ["shadowed"]
                                && body
                                    .scopes
                                    .enclosing(body.scopes.scope_of(id))
                                    .any(|(_, s)| s.introduced_by.is_some()) =>
                        {
                            Some(body.scopes.scope_of(id))
                        }
                        _ => None,
                    })?;
                    Some((f, body, scope))
                })
                .expect("`shadowed` use in pattern scope");
            let resolved = vlie_name_resolution::resolve_name_in_body(
                d,
                &fim,
                resolve_func,
                &resolve_body,
                shadowed_scope,
                "shadowed",
                vlie_name_resolution::Namespace::Value,
                &vlie_inference_bodies::InferredFacts,
            );
            let resolved_is_local = matches!(
                resolved.first(),
                Some(vlie_name_resolution::ResolvedName::Local(_))
            );
            assert_eq!(
                resolved_is_local, expected_introduced,
                "{label}: resolve_name_in_body got {resolved:?}"
            );

            // Check visible_names_at in `bare` at the conditional pattern scope.
            let (bare_func, bare_scope) = funcs
                .iter()
                .copied()
                .find_map(|f| {
                    let body = vlie_hir_queries::function_body(d, f);
                    let scope = body.scopes.iter().find_map(|(idx, s)| {
                        (s.introduced_by.is_some()
                            && s.bindings
                                .iter()
                                .any(|&id| body.body.bindings[id].name == "introduced"))
                        .then_some(idx)
                    })?;
                    Some((f, scope))
                })
                .expect("pattern introduction scope in `bare`");
            let visible = vlie_name_completion::visible_names_at(
                d,
                bare_func,
                bare_scope,
                vlie_name_resolution::Namespace::Value,
                Some("introduced"),
                &vlie_inference_bodies::InferredFacts,
            );
            assert_eq!(
                visible.iter().any(|c| c.name == "introduced"),
                expected_introduced,
                "{label}: visible_names_at got {visible:?}"
            );

            // Check IDE completion (receiver and bare) on the unchanged bodies.
            let use_base = text.find("void use").unwrap();
            let recv_at = TextSize::from(
                (use_base + text[use_base..].find("shadowed.\n").unwrap() + "shadowed.".len())
                    as u32,
            );
            let recv = completion(d, file, recv_at);
            let recv_names = labels(&recv);
            assert_eq!(
                recv_names.contains(&"aOp"),
                expected_introduced,
                "{label}: receiver completion {recv_names:?}"
            );
            assert_eq!(
                recv_names.contains(&"bOp"),
                !expected_introduced,
                "{label}: receiver completion {recv_names:?}"
            );

            let bare_base = text.find("void bare").unwrap();
            let bare_at = TextSize::from(
                (bare_base + text[bare_base..].find("        int\n").unwrap() + "        int".len())
                    as u32,
            );
            let bare = completion(d, file, bare_at);
            assert_eq!(
                labels(&bare).contains(&"introduced"),
                expected_introduced,
                "{label}: bare completion {:?}",
                labels(&bare)
            );
        };

        assert_state(&db, &sealed_src, true, "sealed S selector");

        // Change ONLY `selector()`'s return type from `S` to `E`; `use` and `bare` are untouched.
        db.set_file_text(file, &enum_src);
        assert_state(&db, &enum_src, false, "enum E selector");

        // Change `selector()` back to `S`.
        db.set_file_text(file, &sealed_src);
        assert_state(&db, &sealed_src, true, "restored sealed S selector");
    }
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The structural fallback of receiver resolution (REQ-8758): what the
//! expression before a `.` stands for when body lowering left it out.
//!
//! Java reads `this` after a `.` as a qualified `Outer.this` only after a
//! name, and `super`, `class` and `super(...)` after any expression, so an
//! incomplete `this.` or `timer.` followed on the next line by `this.x`,
//! `super.x()` or `class Local {}` parses as the qualifier of the keyword
//! the next line begins. Lowering keeps such a qualifier as text, so the
//! receiver the cursor follows has no entry in the body's source map and no
//! inferred type. The receiver is then read from the tree around it: `this`
//! and `super` from the enclosing class here, and a name or a member access
//! by [`chain`] from the names in force where it stands. A Kotlin `this`
//! inside an object expression whose body holds no complete expression yet
//! is found the same way.

mod chain;
#[cfg(test)]
mod test_support;

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_hir_queries::FunctionLoc;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::receiver::{Receiver, named_type};
use crate::implementation::all_supertypes;
use crate::navigation::{is_type_declaration, source_type, type_decl};

/// What `receiver`, a node absent from the body source map, stands
/// for. `core` is its range without leading trivia; `bodies` are the file's
/// function bodies. Any other expression, such as a call whose result the
/// qualifier of a `super` took, stands for nothing that can be read
/// without inference, and offers nothing.
pub(super) fn receiver_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    core: TextRange,
    bodies: &[FunctionLoc<'db>],
    kotlin: bool,
) -> Option<Receiver<'db>> {
    match receiver.kind() {
        SyntaxKind::THIS_EXPR | SyntaxKind::KT_THIS_EXPR => {
            unlowered_this_type(db, file, receiver, core, bodies).map(Receiver::Value)
        }
        SyntaxKind::SUPER_EXPR | SyntaxKind::KT_SUPER_EXPR => {
            unlowered_super_type(db, file, receiver, core, bodies).map(Receiver::Value)
        }
        SyntaxKind::NAME_EXPR
        | SyntaxKind::KT_NAME_EXPR
        | SyntaxKind::FIELD_ACCESS_EXPR
        | SyntaxKind::KT_DOT_EXPR
        | SyntaxKind::KT_SAFE_ACCESS_EXPR => {
            chain::chain_receiver(db, file, receiver, bodies, kotlin)
        }
        _ => None,
    }
}

/// The class a Kotlin `this@Label` names, which `receiver` is when it is
/// one, before any lookup of the receiver's own type.
pub(super) fn labeled_this_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
) -> Option<TypeId<'db>> {
    if receiver.kind() != SyntaxKind::KT_THIS_EXPR {
        return None;
    }
    let label = kotlin_label(receiver)??;
    enclosing_labeled_class(db, file, receiver, &label)
}

/// The anonymous or local class `node` declares, among the classes the
/// bodies declare: a creation, an object expression, an enum constant with
/// a body, or a local class declaration. The body of such a class has no
/// lowered expression until it holds a complete one, so the class is found
/// by its declaration, not by the code inside it.
pub(super) fn declared_inner_class<'db>(
    db: &'db dyn Db,
    bodies: &[FunctionLoc<'db>],
    node: &SyntaxNode,
) -> Option<TypeId<'db>> {
    for &func in bodies {
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let declares = |site: &vlie_hir_queries::CstPtr| {
            site.file_range(body_base) == node.text_range() && site.kind() == node.kind()
        };
        let body = vlie_hir_queries::function_body(db, func);
        if let Some(index) = body
            .body
            .anonymous_classes
            .iter()
            .position(|class| class.declaration_site.as_ref().is_some_and(declares))
        {
            return Some(vlie_hir_queries::anonymous_class_type_id(
                db,
                func,
                index as u32,
            ));
        }
        if let Some(index) = body
            .body
            .local_classes
            .iter()
            .position(|class| declares(&class.declaration_site))
        {
            return vlie_hir_queries::local_class_type_id(db, &body.body, func, index as u32);
        }
    }
    None
}

/// The innermost enclosing class (or Kotlin extension receiver) named by an
/// unqualified `this` at `receiver`.
fn innermost_enclosing_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    core: TextRange,
    bodies: &[FunctionLoc<'db>],
) -> Option<TypeId<'db>> {
    let body_holds_core = |ancestor: &SyntaxNode, body_kind: SyntaxKind| {
        ancestor
            .children()
            .any(|c| c.kind() == body_kind && c.text_range().contains_range(core))
    };
    for ancestor in receiver.ancestors().skip(1) {
        if ancestor.kind() == SyntaxKind::KT_FUN_DECL
            && let Some(recv_type) = ancestor
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
        {
            return named_type(db, file, &crate::navigation::name_segments(&recv_type));
        }
        let in_anonymous_body = match ancestor.kind() {
            SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT => {
                body_holds_core(&ancestor, SyntaxKind::CLASS_BODY)
            }
            SyntaxKind::KT_OBJECT_LITERAL => body_holds_core(&ancestor, SyntaxKind::KT_CLASS_BODY),
            _ => false,
        };
        if in_anonymous_body && let Some(tid) = declared_inner_class(db, bodies, &ancestor) {
            return Some(tid);
        }
        if is_type_declaration(ancestor.kind()) {
            let is_local = ancestor
                .ancestors()
                .skip(1)
                .any(|a| matches!(a.kind(), SyntaxKind::BLOCK | SyntaxKind::KT_BLOCK));
            if is_local {
                return declared_inner_class(db, bodies, &ancestor);
            }
            return source_type(db, file, &ancestor);
        }
    }
    None
}

/// Label attached to a Kotlin `this@Label` or `super@Label` node:
/// `None` if no `@` token is present, `Some(Some(name))` if labeled, or
/// `Some(None)` if `@` has no label identifier.
fn kotlin_label(node: &SyntaxNode) -> Option<Option<SmolStr>> {
    let at_pos = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::AT)?
        .text_range()
        .end();
    let ident = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT && t.text_range().start() >= at_pos)
        .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())));
    Some(ident)
}

/// The enclosing class declaration whose simple name matches `label`.
fn enclosing_labeled_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    label: &str,
) -> Option<TypeId<'db>> {
    receiver
        .ancestors()
        .skip(1)
        .filter(|n| is_type_declaration(n.kind()))
        .find(|n| {
            crate::navigation::header_name(n)
                .is_some_and(|name| crate::navigation::names(&name, label))
        })
        .and_then(|class| source_type(db, file, &class))
}

fn unlowered_this_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    core: TextRange,
    bodies: &[vlie_hir_queries::FunctionLoc<'db>],
) -> Option<TypeId<'db>> {
    match receiver.kind() {
        SyntaxKind::THIS_EXPR => match receiver.first_child() {
            Some(qualifier)
                if matches!(
                    qualifier.kind(),
                    SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::CLASS_TYPE
                ) =>
            {
                named_type(db, file, &crate::navigation::name_segments(&qualifier))
            }
            Some(_) => None,
            None => innermost_enclosing_class(db, file, receiver, core, bodies),
        },
        SyntaxKind::KT_THIS_EXPR => {
            if let Some(label) = kotlin_label(receiver) {
                let label = label?;
                return enclosing_labeled_class(db, file, receiver, &label);
            }
            innermost_enclosing_class(db, file, receiver, core, bodies)
        }
        _ => None,
    }
}

fn unlowered_super_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    core: TextRange,
    bodies: &[vlie_hir_queries::FunctionLoc<'db>],
) -> Option<TypeId<'db>> {
    let view = crate::navigation::view_of(db, file);
    match receiver.kind() {
        SyntaxKind::SUPER_EXPR => match receiver.first_child() {
            Some(qualifier)
                if matches!(
                    qualifier.kind(),
                    SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::CLASS_TYPE
                ) =>
            {
                let tid = named_type(db, file, &crate::navigation::name_segments(&qualifier))?;
                if matches!(
                    type_decl(db, view, tid).kind(db),
                    vlie_declaration_types::DeclKind::Interface
                        | vlie_declaration_types::DeclKind::FunInterface
                ) {
                    Some(tid)
                } else {
                    all_supertypes(db, view, tid).into_iter().next()
                }
            }
            Some(_) => None,
            None => {
                let tid = innermost_enclosing_class(db, file, receiver, core, bodies)?;
                all_supertypes(db, view, tid).into_iter().next()
            }
        },
        SyntaxKind::KT_SUPER_EXPR => {
            if let Some(explicit) = receiver
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
            {
                return named_type(db, file, &crate::navigation::name_segments(&explicit));
            }
            let tid = if let Some(label) = kotlin_label(receiver) {
                let label = label?;
                enclosing_labeled_class(db, file, receiver, &label)?
            } else {
                innermost_enclosing_class(db, file, receiver, core, bodies)?
            };
            all_supertypes(db, view, tid).into_iter().next()
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use rowan::{TextRange, TextSize};
    use vlie_core::Language;
    use vlie_salsa::TestDb;

    use super::test_support::{
        Jdk, Typing, assert_tracker_members_only, jdk_modes, set_jdk, setup_tracker_db, type_at,
    };
    use crate::completion::tests::{end_of, labels};
    use crate::completion::{CompletionKind, completion};

    /// REQ-8758 and REQ-8773: typing `this.` incrementally in a Java class
    /// offers declared and inherited instance members and never type names,
    /// with and without a JDK.
    #[test]
    fn incomplete_this_dot_after_edit_offers_members_only() {
        let sites = [
            "/*METHOD_END*/",
            "/*METHOD_BEFORE_CALL*/",
            "/*CTOR_BEFORE_THIS*/",
            "/*CTOR_BEFORE_FINAL*/",
            "/*CTOR_BEFORE_DELEGATION*/",
            "/*BEFORE_SUPER*/",
            "/*BEFORE_LOCAL_CLASS*/",
        ];
        for jdk in jdk_modes() {
            for typing in [Typing::PerKeystroke, Typing::SingleEdit] {
                for site in sites {
                    let (mut db, file) = setup_tracker_db(jdk);
                    let at = type_at(&mut db, file, site, "\n        this.", typing);
                    let found = completion(db.db(), file, at);
                    assert_tracker_members_only(
                        &found,
                        &format!("jdk={jdk:?} typing={typing:?} site={site}"),
                        jdk,
                    );
                }

                // Keyword prefixes after `this.` still route to member completion.
                for (typed, expected_member) in [
                    ("this.new", "newMetric"),
                    ("this.for", "format"),
                    ("this.this", "thisMetric"),
                    ("this.super", "superMetric"),
                    ("this.class", "classify"),
                    ("this.int", "interval"),
                ] {
                    let (mut db, file) = setup_tracker_db(jdk);
                    let at = type_at(
                        &mut db,
                        file,
                        "/*KEYWORD_PREFIX*/",
                        &format!("\n        {typed}"),
                        typing,
                    );
                    let found = completion(db.db(), file, at);
                    let names = labels(&found);
                    let label = format!("jdk={jdk:?} typing={typing:?} typed={typed}");
                    assert!(
                        names.contains(&expected_member),
                        "{label}: expected {expected_member} in {names:?}"
                    );
                    for forbidden in ["IMetricsTracker", "PoolEntry", "Gauge", "Timer"] {
                        assert!(
                            !names.contains(&forbidden),
                            "{label}: unexpected type {forbidden} in {names:?}"
                        );
                    }
                }
            }
        }
    }

    /// REQ-8758, REQ-8773, REQ-9330: parser-merged receivers (`field.` or
    /// `local.` or `super.` before `this.`), bare dots, invalid `this.this.`,
    /// and local/anonymous `this.` all resolve cleanly without offering types.
    #[test]
    fn parser_merged_receivers_and_bare_dots_never_offer_types() {
        // A field and a parameter before `this.connectionObtainTimer = ...`.
        for (typed, what) in [
            ("\n        connectionObtainTimer.", "field before this."),
            ("\n        timer.", "param before this."),
        ] {
            let (mut db, file) = setup_tracker_db(Jdk::Absent);
            let at = type_at(
                &mut db,
                file,
                "/*CTOR_BEFORE_THIS*/",
                typed,
                Typing::SingleEdit,
            );
            let names = labels(&completion(db.db(), file, at)).join(" ");
            assert!(names.contains("record"), "{what}: {names}");
            assert!(!names.contains("Timer"), "{what}: {names}");
        }

        // `super.` before `this.` resolves superclass members.
        let (mut db, file) = setup_tracker_db(Jdk::Absent);
        let at = type_at(
            &mut db,
            file,
            "/*CTOR_BEFORE_THIS*/",
            "\n        super.",
            Typing::SingleEdit,
        );
        let found = completion(db.db(), file, at);
        let names = labels(&found);
        assert!(
            names.contains(&"trackBase"),
            "super before this.: {names:?}"
        );
        assert!(!names.contains(&"Timer"), "super before this.: {names:?}");

        // Bare `{ . }` and invalid `this.this.` offer an empty list.
        let text = "\
class PoolEntry {}
class A {
    int x;
    void f() { . }
    void g() { this.this. }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let bare = completion(db.db(), file, end_of(text, "void f() { ."));
        assert_eq!(labels(&bare), Vec::<&str>::new());
        let double_this = completion(db.db(), file, end_of(text, "this.this."));
        assert_eq!(labels(&double_this), Vec::<&str>::new());

        // Anonymous and local class `this.` before another `this.`.
        let inner = "\
class Base { void baseOp() {} }
class Outer {
    int outerField;
    void m() {
        Base b = new Base() {
            int anonField;
            void run() {
                this.
                this.anonField = 1;
            }
        };
        class Local {
            int localField;
            void work() {
                this.
                this.localField = 2;
            }
        }
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(inner).0;
        db.seal_workspace();
        let anon = completion(
            db.db(),
            file,
            end_of(inner, "void run() {\n                this."),
        );
        let anon_names = labels(&anon);
        assert!(
            anon_names.contains(&"anonField") && anon_names.contains(&"baseOp"),
            "anon this.: {anon_names:?}"
        );
        assert!(!anon_names.contains(&"Outer"), "anon this.: {anon_names:?}");

        let local = completion(
            db.db(),
            file,
            end_of(inner, "void work() {\n                this."),
        );
        let local_names = labels(&local);
        assert!(
            local_names.contains(&"localField"),
            "local this.: {local_names:?}"
        );
        assert!(
            !local_names.contains(&"Outer"),
            "local this.: {local_names:?}"
        );

        // Qualified `Outer.this.` before another `this.` resolves `Outer`'s members.
        let qualified = "\
class PoolEntry {}
class Outer {
    int outerField;
    class Inner {
        int innerField;
        void f() {
            Outer.this.
            this.innerField = 1;
        }
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(qualified).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(qualified, "Outer.this."));
        let names = labels(&found);
        assert!(names.contains(&"outerField"), "Outer.this.: {names:?}");
        assert!(!names.contains(&"PoolEntry"), "Outer.this.: {names:?}");
    }

    /// REQ-8758 and REQ-8773 in Kotlin: incremental `this.` and keyword
    /// prefixes after `this.` offer class members only with or without a
    /// JDK, and bare `.` is empty.
    #[test]
    fn kotlin_incomplete_this_dot_after_edit_offers_members_only() {
        let support = "\
package p.metrics

interface IMetricsTracker
class Gauge
class Timer { fun record() {} }
open class BaseTracker { fun trackBase() {} }
";
        let tracker = "\
package p

import p.metrics.BaseTracker
import p.metrics.Gauge
import p.metrics.IMetricsTracker
import p.metrics.Timer

class KtTracker(timer: Timer, gauge: Gauge) : BaseTracker(), IMetricsTracker {
    val obtainTimer: Timer
    val totalGauge: Gauge

    init {
        /*KT_INIT_BEFORE_THIS*/
        this.obtainTimer = timer
        /*KT_INIT_BEFORE_VAL*/
        totalGauge = gauge
    }

    fun newMetric() {}
    fun format() {}
    fun thisMetric() {}

    fun record() {
        /*KT_BEFORE_STMT*/
        obtainTimer.record()
        /*KT_BEFORE_THIS*/
        this.obtainTimer.record()
        /*KT_BEFORE_SUPER*/
        super.trackBase()
        /*KT_BEFORE_LOCAL_CLASS*/
        class Local
        /*KT_END*/
    }
}
";
        let kotlin_tracker = |jdk| {
            let mut db = TestDb::new();
            db.add_file_at("src/p/metrics/Support.kt", support, Language::Kotlin);
            db.add_file_at(
                "src/other/PoolEntry.kt",
                "package other\nclass PoolEntry",
                Language::Kotlin,
            );
            let (file, _) = db.add_file_at("src/p/KtTracker.kt", tracker, Language::Kotlin);
            set_jdk(&mut db, jdk);
            db.seal_workspace();
            let _ = vlie_parse_queries::queries::full_cst(db.db(), file);
            let _ = vlie_parse_queries::queries::diet_cst(db.db(), file);
            (db, file)
        };
        let instance_members: &[&str] = &["obtainTimer", "totalGauge", "trackBase"];
        let cases = [
            ("/*KT_INIT_BEFORE_THIS*/", "this.", instance_members),
            ("/*KT_INIT_BEFORE_VAL*/", "this.", instance_members),
            ("/*KT_BEFORE_STMT*/", "this.", instance_members),
            ("/*KT_BEFORE_THIS*/", "this.", instance_members),
            ("/*KT_BEFORE_SUPER*/", "this.", instance_members),
            ("/*KT_BEFORE_LOCAL_CLASS*/", "this.", instance_members),
            ("/*KT_END*/", "this.", instance_members),
            ("/*KT_END*/", "this.new", &["newMetric"]),
            ("/*KT_END*/", "this.for", &["format"]),
            ("/*KT_END*/", "this.this", &["thisMetric"]),
        ];
        for jdk in jdk_modes() {
            for typing in [Typing::PerKeystroke, Typing::SingleEdit] {
                for (site, typed, expected) in cases {
                    let (mut db, file) = kotlin_tracker(jdk);
                    let at = type_at(&mut db, file, site, &format!("\n        {typed}"), typing);
                    let found = completion(db.db(), file, at);
                    let names = labels(&found);
                    let label = format!("jdk={jdk:?} typing={typing:?} site={site} typed={typed}");
                    assert!(
                        expected.iter().all(|member| names.contains(member)),
                        "{label}: expected {expected:?} in {names:?}"
                    );
                    // The postfix templates after `this.` aren't members.
                    assert!(
                        found
                            .items
                            .iter()
                            .filter(|item| item.kind != CompletionKind::Snippet)
                            .all(|item| matches!(
                                item.kind,
                                CompletionKind::Field
                                    | CompletionKind::Method
                                    | CompletionKind::Property
                            )),
                        "{label}: unexpected non-member in {:?}",
                        found.items
                    );
                }
            }
        }

        let bare = "class PoolEntry\nclass K { fun f() { . } }\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(bare).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(bare, "fun f() { ."));
        assert_eq!(labels(&found), Vec::<&str>::new());
    }

    /// REQ-8773 in Kotlin: `this@Outer.` is the labeled class before any
    /// lookup of the receiver's own type, so an inner class's members stay
    /// out and the outer class's, own and inherited, come in.
    #[test]
    fn a_kotlin_labeled_this_offers_the_labeled_class_before_the_inner_one() {
        let text = "\
class PoolEntry
open class Base { fun baseOp() {} }
class Outer : Base() {
    val outerVal = 1
    inner class Inner {
        val innerVal = 2
        fun f() {
            this@Outer.
        }
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "this@Outer."));
        let names = labels(&found);
        assert!(
            names.contains(&"outerVal") && names.contains(&"baseOp"),
            "this@Outer.: {names:?}"
        );
        assert!(
            !names.contains(&"innerVal") && !names.contains(&"PoolEntry"),
            "this@Outer.: {names:?}"
        );
    }

    /// REQ-8773 in Kotlin: `super.` offers the members of the superclass
    /// and not the class's own, with the typed prefix replaced.
    #[test]
    fn a_kotlin_super_offers_the_superclass_members() {
        let text = "\
class PoolEntry
open class Base { fun baseOp() {} fun other() {} }
class Child : Base() {
    val own = 1
    fun f() {
        super.
    }
    fun g() {
        super.ba
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let bare = completion(db.db(), file, end_of(text, "super."));
        let names = labels(&bare);
        assert!(
            names.contains(&"baseOp") && names.contains(&"other"),
            "super.: {names:?}"
        );
        assert!(
            !names.contains(&"own") && !names.contains(&"PoolEntry"),
            "super.: {names:?}"
        );
        assert!(bare.replace.is_empty(), "super.: {:?}", bare.replace);

        let prefixed_at = end_of(text, "super.ba");
        let prefixed = completion(db.db(), file, prefixed_at);
        let names = labels(&prefixed);
        assert!(names.contains(&"baseOp"), "super.ba: {names:?}");
        assert!(
            !names.contains(&"other") && !names.contains(&"own"),
            "super.ba: {names:?}"
        );
        assert_eq!(
            prefixed.replace,
            TextRange::new(prefixed_at - TextSize::of("ba"), prefixed_at)
        );
    }
}

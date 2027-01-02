// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Live `WalkFacts`, published `switch_is_enhanced_in`, cyclic/diamond bounds,
//! and JLS 6.3.2 pattern-variable completion for Java enhanced switches.

use std::sync::Arc;

use vlie_declaration_index::{ClassViewKey, classpath_type_id, resolve_type_id_in_view};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Body, Expr, ExprTypeMap, FunctionLoc, InferenceResult, function_body};
use vlie_inference_branch_coverage::flow_match::expected_exhaustive_switches;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::resolution_facts::{WalkFacts, switch_is_enhanced_in};
use vlie_name_resolution::ResolutionFacts as _;
use vlie_name_resolution::completion::local_named_in_force;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::ClasspathInput;
use vlie_test_mocks::{MemoryClassArchive, TestDb};
use vlie_type_model::{CaptureBounds, CaptureSite, InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::support::nominal;

#[test]
fn live_walk_and_published_switch_enhancement_handle_cycles_diamonds_and_flexible_selectors() {
    let java_lang = "\
package java.lang;
public class Object {}
public final class String {}
public final class Integer {}
public final class Long {}
public interface Runnable {}";

    let source = "\
class Probe<R extends Runnable, U extends R, V extends R, TDiamond extends U & V> {
    void check(Object o, Object x) {
        if (!(o instanceof String s)) {
            switch (x) {
                case 1 -> { return; }
            }
        }
        Object after = s;
    }
}";

    let archive = Arc::new(MemoryClassArchive::new());
    let virtual_jar = "/virtual/cyclic_and_diamond.jar";
    archive.add_signed_class(
        virtual_jar,
        "p/BinaryCyclic",
        "<A:TB;B:TA;>Ljava/lang/Object;",
    );
    archive.add_signed_class(
        virtual_jar,
        "p/BinaryDiamond",
        "<R::Ljava/lang/Runnable;U:TR;V:TR;T:TU;:TV;>Ljava/lang/Object;",
    );
    let entry = archive.jar_entry(virtual_jar);

    let (mut fixture, sf) = TestDb::single_java(source);
    fixture.add_java(java_lang);
    fixture.db_mut().set_class_archive_reader(Some(archive));
    let cp = ClasspathInput::new(fixture.db(), vec![entry].into());
    fixture.db_mut().set_classpath(cp);
    fixture.seal_workspace();

    let db = fixture.db();
    let file_id = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file_id);
    let fim = file_import_map(db, sf);
    let func = FunctionLoc::of_member(db, file_id, ItemLoc::top_level(0), 0);
    let bwsm = function_body(db, func);

    let (switch_id, scrutinee, non_match_id) = {
        let (sw, sc) = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Match { scrutinee, .. } => Some((id, *scrutinee)),
                _ => None,
            })
            .expect("switch expr");
        let trailing_s = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| {
                matches!(e, Expr::Path(p) if p.segments.as_ref() == ["s"]).then_some(id)
            })
            .expect("trailing s read");
        (sw, sc, trailing_s)
    };
    let after_scope = bwsm.scopes.scope_of(non_match_id);
    let out_of_bounds = {
        let mut scratch = Body::default();
        let mut last = non_match_id;
        for _ in 0..=bwsm.body.exprs.len() {
            last = scratch.exprs.alloc(Expr::Missing);
        }
        last
    };

    let probe_cls = resolve_type_id_in_view(db, view, "", "Probe").expect("Probe");
    let binary_cyclic = classpath_type_id(db, "p", "BinaryCyclic").expect("BinaryCyclic");
    let binary_diamond = classpath_type_id(db, "p", "BinaryDiamond").expect("BinaryDiamond");
    let object_ty = nominal(
        db,
        resolve_type_id_in_view(db, view, "java.lang", "Object").expect("Object"),
    );
    let string_ty = nominal(
        db,
        resolve_type_id_in_view(db, view, "java.lang", "String").expect("String"),
    );
    let int_box = nominal(
        db,
        resolve_type_id_in_view(db, view, "java.lang", "Integer").expect("Integer"),
    );
    let long_box = nominal(
        db,
        resolve_type_id_in_view(db, view, "java.lang", "Long").expect("Long"),
    );
    let runnable_id = resolve_type_id_in_view(db, view, "java.lang", "Runnable").expect("Runnable");

    let self_cyclic_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: probe_cls,
            index: 0,
            upper: Type::capture_self_placeholder(db, probe_cls, 0),
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    let ph = |idx| Type::capture_self_placeholder(db, probe_cls, idx);
    let raw_two_cycle_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: probe_cls,
            index: 0,
            upper: ph(1),
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::new([CaptureBounds {
                index: 1,
                upper: ph(0),
                lower: None,
            }]),
        },
        Nullability::Unknown,
    );
    assert!(!raw_two_cycle_capture.has_error(db));
    let f_bounded_capture = Type::capture_group(
        db,
        probe_cls,
        CaptureSite::Expression(0),
        &[CaptureBounds {
            index: 0,
            upper: Type::new(
                db,
                TypeKind::Applied {
                    base: runnable_id,
                    args: Box::new([TypeArg::Invariant(ph(0))]),
                    outer: None,
                },
                Nullability::NotNull,
            ),
            lower: None,
        }],
        Nullability::Unknown,
    )[0];
    assert!(!f_bounded_capture.has_error(db));
    let group = [
        CaptureBounds {
            index: 0,
            upper: ph(1),
            lower: None,
        },
        CaptureBounds {
            index: 1,
            upper: ph(0),
            lower: None,
        },
        CaptureBounds {
            index: 2,
            upper: ph(0),
            lower: None,
        },
        CaptureBounds {
            index: 3,
            upper: Type::new(
                db,
                TypeKind::Applied {
                    base: runnable_id,
                    args: Box::new([TypeArg::Invariant(ph(0))]),
                    outer: None,
                },
                Nullability::NotNull,
            ),
            lower: None,
        },
    ];
    let mutual_captures = Type::capture_group(
        db,
        probe_cls,
        CaptureSite::Receiver,
        &group,
        Nullability::Unknown,
    );
    fn flexible_of<'db>(db: &'db dyn vlie_salsa::Db, lower: Type<'db>) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Flexible {
                lower,
                upper: lower.with_top_nullability(db, Nullability::Nullable),
            },
            Nullability::Unknown,
        )
    }

    let cases: Vec<(&str, Type<'_>, bool)> = vec![
        ("self-cyclic capture", self_cyclic_capture, false),
        ("raw 2-capture cycle", raw_two_cycle_capture, false),
        ("capture leading into 2-cycle", mutual_captures[2], false),
        (
            "capture with error-poisoned cyclic arg",
            mutual_captures[3],
            false,
        ),
        ("valid F-bounded capture", f_bounded_capture, true),
        (
            "raw capture_self_placeholder",
            Type::capture_self_placeholder(db, probe_cls, 0),
            false,
        ),
        (
            "binary cyclic type parameter <A:TB;B:TA;>",
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: binary_cyclic,
                    index: 0,
                },
                Nullability::NotNull,
            ),
            false,
        ),
        (
            "binary diamond type parameter <T:TU;:TV;>",
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: binary_diamond,
                    index: 3,
                },
                Nullability::NotNull,
            ),
            true,
        ),
        (
            "source erroneous second TypeParam bound <TDiamond extends U & V>",
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: probe_cls,
                    index: 3,
                },
                Nullability::NotNull,
            ),
            false,
        ),
        (
            "source diamond intersection (U & V) over shared R",
            Type::new(
                db,
                TypeKind::Intersection(Box::new([
                    Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: probe_cls,
                            index: 1,
                        },
                        Nullability::NotNull,
                    ),
                    Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: probe_cls,
                            index: 2,
                        },
                        Nullability::NotNull,
                    ),
                ])),
                Nullability::NotNull,
            ),
            true,
        ),
        ("flexible String!", flexible_of(db, string_ty), false),
        ("flexible Integer!", flexible_of(db, int_box), false),
        ("flexible Long!", flexible_of(db, long_box), true),
        ("flexible Object!", flexible_of(db, object_ty), true),
    ];

    for (label, ty, expected) in cases {
        // 1. Live `WalkFacts::switch_is_enhanced` + JLS 6.3.2 pattern-variable completion.
        let mut ctx = InferenceContext::new(db, func, bwsm.clone(), fim.clone());
        assert!(
            !WalkFacts::new(&ctx).switch_is_enhanced(db, func, switch_id),
            "unrecorded selector in WalkFacts: {label}"
        );
        ctx.in_progress
            .record_expr(scrutinee, InferTy::Resolved(ty));
        let walk_facts = WalkFacts::new(&ctx);
        assert_eq!(
            walk_facts.switch_is_enhanced(db, func, switch_id),
            expected,
            "WalkFacts `{label}`"
        );
        assert!(!walk_facts.switch_is_enhanced(db, func, non_match_id));
        assert!(!walk_facts.switch_is_enhanced(db, func, out_of_bounds));
        assert_eq!(
            local_named_in_force(db, &fim, func, &bwsm, after_scope, "s", &|sw| {
                walk_facts.switch_is_enhanced(db, func, sw)
            })
            .is_some(),
            expected,
            "JLS 6.3.2 local_named_in_force `{label}`"
        );

        // 2. Published `switch_is_enhanced_in` and `expected_exhaustive_switches`.
        let mut slots = vec![None; bwsm.body.exprs.len()];
        slots[scrutinee.into_raw().into_u32() as usize] = Some(ty);
        let mut infer = InferenceResult::empty();
        infer.expr_types = ExprTypeMap::from_slots(slots);
        assert_eq!(
            switch_is_enhanced_in(db, func, switch_id, &infer),
            expected,
            "switch_is_enhanced_in `{label}`"
        );
        assert!(!switch_is_enhanced_in(db, func, non_match_id, &infer));
        assert!(!switch_is_enhanced_in(db, func, out_of_bounds, &infer));
        assert_eq!(
            expected_exhaustive_switches(db, view, &bwsm.body, &infer).contains(&switch_id),
            expected,
            "expected_exhaustive_switches `{label}`"
        );
    }

    // Unreadable synthetic Anonymous origin is rejected consistently.
    let unreadable_anon = nominal(
        db,
        vlie_salsa::TypeId::new(
            db,
            vlie_salsa::DeclOrigin::Anonymous {
                file: file_id,
                top_level: Some(0),
                nesting: Box::new([]),
                owner: vlie_salsa::BodyOwner::Member(0),
                inner: Box::new([]),
                anon_index: 99,
            },
            vlie_salsa::FqName::empty(),
        ),
    );
    assert!(
        !vlie_inference_context::resolution_facts::selector_type_is_enhanced(
            db,
            view,
            unreadable_anon
        )
    );
}

// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which value of a `when` subject an expression names.

use vlie_declaration_index::resolve_type_id_from;
use vlie_hir_queries::{Expr, ExprId, LiteralKind, MemberId, WhenCase};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::when_case::{case_in_progress, when_case};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferTy, Type};

use crate::support::{call_of, context, expr_where, kotlin};

/// An enum, an object, a companion and a plain class, with a body that holds
/// one expression of each form.
const SOURCE: &str = "fun f() { use(true, false, null, 1, \"s\", 'c', 1.5, name, other.name) }
enum class Color { RED, GREEN; fun mix() {} }
object Single
class Plain { companion object; val p = 1 }
interface Face
annotation class Mark";

fn in_body(check: impl for<'db> FnOnce(&mut InferenceContext<'db>)) {
    let (db, file) = kotlin(SOURCE);
    check(&mut context(db.db(), file, 0));
}

fn class<'db>(ctx: &InferenceContext<'db>, name: &str) -> TypeId<'db> {
    resolve_type_id_from(ctx.db, ctx.file, "", name).expect("a class of the file")
}

/// A name of the body, which each test resolves as it needs.
fn named<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    expr_where(
        ctx,
        |expr| matches!(expr, Expr::Path(path) if path.segments[0] == "name"),
    )
}

/// The first literal of the body whose kind is `wanted`.
fn literal<'db>(ctx: &InferenceContext<'db>, wanted: impl Fn(&LiteralKind) -> bool) -> ExprId<'db> {
    expr_where(
        ctx,
        |expr| matches!(expr, Expr::Literal(literal) if wanted(&literal.kind)),
    )
}

/// The case `named` has as these two resolve it.
fn resolved_case<'db>(
    ctx: &InferenceContext<'db>,
    member: Option<(TypeId<'db>, u32)>,
    referenced: Option<TypeId<'db>>,
) -> Option<WhenCase<'db>> {
    let expr = &ctx.bwsm.body.exprs[named(ctx)];
    when_case(ctx.db, ctx.file, expr, member, referenced)
}

#[test]
fn of_the_literals_only_null_and_the_booleans_are_cases() {
    in_body(|ctx| {
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call_of(ctx, "use")] else {
            panic!("a call");
        };
        let cases: Vec<_> = args[..7]
            .iter()
            .map(|&arg| when_case(ctx.db, ctx.file, &ctx.bwsm.body.exprs[arg], None, None))
            .collect();
        let none = None;
        assert_eq!(
            cases,
            [
                Some(WhenCase::Boolean(true)),
                Some(WhenCase::Boolean(false)),
                Some(WhenCase::Null),
                none,
                none,
                none,
                none,
            ]
        );
    });
}

/// A literal is its value whatever a stale resolution says.
#[test]
fn a_literal_names_no_declaration() {
    in_body(|ctx| {
        let literal = literal(ctx, |kind| matches!(kind, LiteralKind::Int(_)));
        let entry = Some((class(ctx, "Color"), 0));
        let object = Some(class(ctx, "Single"));
        let expr = &ctx.bwsm.body.exprs[literal];
        assert_eq!(when_case(ctx.db, ctx.file, expr, entry, object), None);
    });
}

#[test]
fn an_enum_entry_is_a_case_and_no_other_member_is() {
    in_body(|ctx| {
        let color = class(ctx, "Color");
        let members = ctx.type_decl(color).members(ctx.db);
        let index = |name: &str| {
            let index = members
                .iter()
                .position(|member| member.name.as_str() == name);
            u32::try_from(index.expect("the member")).expect("a small index")
        };
        for (name, entry) in [("RED", true), ("GREEN", true), ("mix", false)] {
            let index = index(name);
            let expected = entry.then(|| WhenCase::Enum(MemberId::new(color, index)));
            assert_eq!(
                resolved_case(ctx, Some((color, index)), None),
                expected,
                "{name}"
            );
        }
        assert_eq!(resolved_case(ctx, Some((color, 99)), None), None);
        let plain = class(ctx, "Plain");
        for index in 0..3 {
            assert_eq!(resolved_case(ctx, Some((plain, index)), None), None);
        }
        // A member decides even where the name is an object's too.
        let object = Some(class(ctx, "Single"));
        assert_eq!(resolved_case(ctx, Some((plain, 0)), object), None);
    });
}

#[test]
fn an_object_is_a_case_and_a_class_with_instances_is_not() {
    in_body(|ctx| {
        let companion = TypeId::new(
            ctx.db,
            DeclOrigin::Source(ctx.file),
            FqName::from_segments("", &["Plain", "Companion"]),
        );
        let missing = TypeId::new(
            ctx.db,
            DeclOrigin::Error,
            FqName::from_segments("", &["Missing"]),
        );
        for (name, id, is_case) in [
            ("an object", class(ctx, "Single"), true),
            ("a companion", companion, true),
            ("a class", class(ctx, "Plain"), false),
            ("an enum", class(ctx, "Color"), false),
            ("an interface", class(ctx, "Face"), false),
            ("an annotation", class(ctx, "Mark"), false),
            ("a missing class", missing, false),
        ] {
            let expected = is_case.then_some(WhenCase::Class(id));
            assert_eq!(resolved_case(ctx, None, Some(id)), expected, "{name}");
        }
        assert_eq!(resolved_case(ctx, None, None), None, "a variable");
    });
}

#[test]
fn a_null_value_is_the_null_case_while_its_body_is_inferred() {
    in_body(|ctx| {
        let expr = named(ctx);
        assert_eq!(case_in_progress(ctx, expr), None);
        let null = InferTy::Resolved(Type::null_type(ctx.db));
        ctx.in_progress.record_expr(expr, null);
        // Its type decides before what it resolves to.
        ctx.in_progress
            .path_resolutions
            .insert(expr, ResolvedName::Type(class(ctx, "Single")));
        assert_eq!(case_in_progress(ctx, expr), Some(WhenCase::Null));
    });
}

#[test]
fn a_literal_is_its_case_while_its_body_is_inferred() {
    in_body(|ctx| {
        let literal = literal(ctx, |kind| matches!(kind, LiteralKind::Bool(false)));
        assert_eq!(
            case_in_progress(ctx, literal),
            Some(WhenCase::Boolean(false))
        );
    });
}

#[test]
fn a_case_is_read_from_what_the_path_resolved_to() {
    in_body(|ctx| {
        let (color, single) = (class(ctx, "Color"), class(ctx, "Single"));
        let expr = named(ctx);
        let entry = Some(WhenCase::Enum(MemberId::new(color, 1)));
        for (name, expected) in [
            (
                ResolvedName::Member {
                    owner: color,
                    member_index: 1,
                },
                entry,
            ),
            (
                ResolvedName::Extension {
                    receiver: color,
                    member_index: 1,
                },
                entry,
            ),
            (ResolvedName::Type(single), Some(WhenCase::Class(single))),
            (ResolvedName::Type(color), None),
            (ResolvedName::Error, None),
        ] {
            ctx.in_progress.path_resolutions.insert(expr, name.clone());
            assert_eq!(case_in_progress(ctx, expr), expected, "{name:?}");
        }
    });
}

/// `Color.RED` resolves as a field of the class its qualifier names.
#[test]
fn a_case_is_read_from_the_field_a_qualified_name_selects() {
    in_body(|ctx| {
        let (color, plain) = (class(ctx, "Color"), class(ctx, "Plain"));
        let access = expr_where(ctx, |expr| matches!(expr, Expr::FieldAccess { .. }));
        for (field, expected) in [
            (
                Some((color, 0)),
                Some(WhenCase::Enum(MemberId::new(color, 0))),
            ),
            (Some((plain, 0)), None),
            (None, None),
        ] {
            ctx.in_progress.field_resolutions.insert(access, field);
            assert_eq!(case_in_progress(ctx, access), expected, "{field:?}");
        }
    });
}

#[test]
fn a_case_is_read_from_the_type_a_name_stands_for() {
    in_body(|ctx| {
        let (single, plain) = (class(ctx, "Single"), class(ctx, "Plain"));
        let expr = named(ctx);
        // The recorded type comes before the resolution of the path.
        ctx.in_progress
            .path_resolutions
            .insert(expr, ResolvedName::Type(plain));
        ctx.in_progress.record_type_name(expr, single);
        assert_eq!(case_in_progress(ctx, expr), Some(WhenCase::Class(single)));
    });
}

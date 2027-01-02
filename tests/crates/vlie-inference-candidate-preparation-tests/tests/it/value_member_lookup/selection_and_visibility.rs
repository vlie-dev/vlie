// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Field/property selection, Java/Kotlin hiding, API-version bounds, and composite receiver tests
//! for `value_member_lookup`.

use vlie_core::KotlinVersion;
use vlie_declaration_index::{KotlinApiUseSite, companion_type_id, source_facade};
use vlie_declaration_types::FieldScope;
use vlie_inference_candidate_preparation::value_member_lookup::{
    select_field, select_field_for_use, select_field_on_receiver_for_use,
};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{applied_ty, context_for, member_index_named, prim_ty, resolve_class};

use super::{base_of, set_kotlin_version, setup_db};

#[test]
fn select_field_returns_none_for_non_applied_and_substitutes_generic_receiver_fields() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class Pair<A, B>(val first: A, val second: B)\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 1, 0);
    assert!(
        select_field(
            &ctx,
            prim_ty(db.db(), PrimitiveType::Int),
            "x",
            FieldScope::Any
        )
        .is_none()
    );
    assert!(select_field(&ctx, Type::new_error(db.db()), "x", FieldScope::Any).is_none());

    let pair = resolve_class(db.db(), "p", "Pair");
    let kt_str = resolve_class(db.db(), "kotlin", "String");
    let kt_int = resolve_class(db.db(), "kotlin", "Int");
    let recv = applied_ty(
        db.db(),
        pair,
        &[
            TypeArg::Invariant(applied_ty(db.db(), kt_str, &[], Nullability::NotNull)),
            TypeArg::Invariant(applied_ty(db.db(), kt_int, &[], Nullability::NotNull)),
        ],
        Nullability::NotNull,
    );

    let first = select_field(&ctx, recv, "first", FieldScope::InstanceOnly).expect("first");
    assert_eq!(first.owner, pair);
    assert_eq!(
        first.member_index,
        member_index_named(db.db(), pair, "first")
    );
    assert_eq!(base_of(db.db(), first.ty), Some(kt_str));
    assert!(!first.hidden);

    let second = select_field(&ctx, recv, "second", FieldScope::InstanceOnly).expect("second");
    assert_eq!(base_of(db.db(), second.ty), Some(kt_int));
    assert!(select_field(&ctx, recv, "absent", FieldScope::Any).is_none());
}

#[test]
fn select_field_java_hiding_and_supertype_accessibility_follow_jls_8_3() {
    let mut db = setup_db();
    db.add_java(
        "package other;\n\
         public class Grand {\n\
             public int hiddenByNearer;\n\
         }\n\
         public class SuperWithPrivate extends Grand {\n\
             private int hiddenByNearer;\n\
             private int onlyInSuper;\n\
             private int shadowedByInterface;\n\
         }\n\
         public interface IfaceConst {\n\
             int shadowedByInterface = 99;\n\
         }\n\
         public class SubWithOwnPrivate extends Grand {\n\
             private String hiddenByNearer;\n\
         }\n\
         public class DiamondTop {\n\
             public String shared;\n\
         }\n\
         public interface LeftIface {\n\
             int sharedConst = 1;\n\
         }\n\
         public interface RightIface extends LeftIface {}\n\
         public class SubYieldsToIface extends SuperWithPrivate implements IfaceConst, RightIface {}\n",
    );
    let (java_sf, _) = db.add_java(
        "package app;\n\
         public class Caller {\n\
             void check() {}\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), java_sf, 0, 0);
    let super_priv = resolve_class(db.db(), "other", "SuperWithPrivate");
    let iface_const = resolve_class(db.db(), "other", "IfaceConst");
    let sub_own = resolve_class(db.db(), "other", "SubWithOwnPrivate");
    let sub_yields = resolve_class(db.db(), "other", "SubYieldsToIface");
    let left_iface = resolve_class(db.db(), "other", "LeftIface");

    // Direct subclass private field hides superclass public field regardless of accessibility.
    let own_hit = select_field(
        &ctx,
        applied_ty(db.db(), sub_own, &[], Nullability::NotNull),
        "hiddenByNearer",
        FieldScope::Any,
    )
    .expect("subclass field hides superclass");
    assert_eq!(own_hit.owner, sub_own);

    let yields_recv = applied_ty(db.db(), sub_yields, &[], Nullability::NotNull);

    // Nearer superclass private field stops superclass chain search, so `Grand.hiddenByNearer` is NOT reached.
    let nearer_hit =
        select_field(&ctx, yields_recv, "hiddenByNearer", FieldScope::Any).expect("nearer private");
    assert_eq!(nearer_hit.owner, super_priv);

    // Inaccessible superclass field yields to accessible interface constant on another direct supertype.
    let iface_hit = select_field(&ctx, yields_recv, "shadowedByInterface", FieldScope::Any)
        .expect("interface constant beats private superclass field");
    assert_eq!(iface_hit.owner, iface_const);

    // When nothing accessible beats it, inaccessible superclass field is still selected for J04001.
    let only_priv =
        select_field(&ctx, yields_recv, "onlyInSuper", FieldScope::Any).expect("only private");
    assert_eq!(only_priv.owner, super_priv);

    // Transitive interface constant reached through superinterface.
    let const_hit =
        select_field(&ctx, yields_recv, "sharedConst", FieldScope::Any).expect("sharedConst");
    assert_eq!(const_hit.owner, left_iface);
}

#[test]
fn select_field_kotlin_visibility_field_shadowing_overrides_and_delegation() {
    let mut db = setup_db();
    db.add_java(
        "package other;\n\
         public class JavaBaseField {\n\
             public String data;\n\
         }\n\
         public class JavaMidPrivateField extends JavaBaseField {\n\
             private String data;\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package app\n\
         open class KtBaseProp {\n\
             open val prop: Any = \"base\"\n\
             open val shared: String = \"kt-base\"\n\
         }\n\
         class KtSubPrivateProp : KtBaseProp() {\n\
             private val otherProp: Int = 1\n\
         }\n\
         class KtOverrider : KtBaseProp() {\n\
             override val prop: String = \"sub\"\n\
         }\n\
         interface PropIface {\n\
             val delegated: Int\n\
         }\n\
         open class PropSuper {\n\
             open val delegated: Int = 1\n\
         }\n\
         class PropDelegator(val d: PropIface) : PropSuper(), PropIface by d\n\
         fun caller() {}\n",
    );
    db.add_java(
        "package other;\n\
         public class JavaHidesOnlyJavaField extends app.KtBaseProp {\n\
             private String shared;\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 6, 0);
    let java_mid = resolve_class(db.db(), "other", "JavaMidPrivateField");
    let java_hides = resolve_class(db.db(), "other", "JavaHidesOnlyJavaField");
    let kt_base = resolve_class(db.db(), "app", "KtBaseProp");
    let kt_sub_priv = resolve_class(db.db(), "app", "KtSubPrivateProp");
    let kt_overrider = resolve_class(db.db(), "app", "KtOverrider");
    let prop_iface = resolve_class(db.db(), "app", "PropIface");
    let prop_delegator = resolve_class(db.db(), "app", "PropDelegator");

    // Private direct Java field hides inherited Java field and falls back to hidden direct field.
    let mid_hit = select_field(
        &ctx,
        applied_ty(db.db(), java_mid, &[], Nullability::NotNull),
        "data",
        FieldScope::InstanceOnly,
    )
    .expect("hidden direct Java field");
    assert_eq!(mid_hit.owner, java_mid);
    assert!(mid_hit.hidden);

    // Private direct Java field still allows an accessible inherited Kotlin property to survive.
    let survives = select_field(
        &ctx,
        applied_ty(db.db(), java_hides, &[], Nullability::NotNull),
        "shared",
        FieldScope::InstanceOnly,
    )
    .expect("inherited Kotlin property survives private Java field");
    assert_eq!(survives.owner, kt_base);
    assert!(!survives.hidden);

    // Private Kotlin property with no accessible supertype returns hidden fallback.
    let priv_only = select_field(
        &ctx,
        applied_ty(db.db(), kt_sub_priv, &[], Nullability::NotNull),
        "otherProp",
        FieldScope::InstanceOnly,
    )
    .expect("private Kotlin property fallback");
    assert_eq!(priv_only.owner, kt_sub_priv);
    assert!(priv_only.hidden);

    // Overriding Kotlin property is selected over superclass property.
    let overrider = select_field(
        &ctx,
        applied_ty(db.db(), kt_overrider, &[], Nullability::NotNull),
        "prop",
        FieldScope::InstanceOnly,
    )
    .expect("overriding property");
    assert_eq!(overrider.owner, kt_overrider);
    assert_eq!(
        base_of(db.db(), overrider.ty),
        Some(resolve_class(db.db(), "kotlin", "String"))
    );

    // Delegated interface property replaces superclass property via `replaced_by_delegation`.
    let delegated = select_field(
        &ctx,
        applied_ty(db.db(), prop_delegator, &[], Nullability::NotNull),
        "delegated",
        FieldScope::InstanceOnly,
    )
    .expect("delegated property");
    assert_eq!(delegated.owner, prop_iface);
    assert!(!delegated.hidden);
}

#[test]
fn select_field_for_use_enforces_kotlin_api_versions_and_shadowing_on_override() {
    let mut db = setup_db();
    set_kotlin_version(&mut db, KotlinVersion::V2_0);
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         open class BaseApi {\n\
             open val shadowed: Int = 1\n\
             @set:kotlin.SinceKotlin(\"2.1\")\n\
             var writeFuture: Int = 1\n\
             @get:kotlin.SinceKotlin(\"2.1\")\n\
             var readFuture: Int = 1\n\
             @kotlin.SinceKotlin(\"2.1\")\n\
             val allFuture: Int = 1\n\
             @kotlin.SinceKotlin(\"2.1\")\n\
             private val privateFuture: Int = 1\n\
         }\n\
         class SubApi : BaseApi() {\n\
             @kotlin.SinceKotlin(\"2.1\")\n\
             override val shadowed: Int = 2\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 2, 0);
    let base_api = resolve_class(db.db(), "p", "BaseApi");
    let sub_api = resolve_class(db.db(), "p", "SubApi");
    let base_recv = applied_ty(db.db(), base_api, &[], Nullability::NotNull);
    let sub_recv = applied_ty(db.db(), sub_api, &[], Nullability::NotNull);

    // `@set:SinceKotlin("2.1")`: available for Read/Reference at 2.0, blocked for Write.
    assert!(
        select_field_for_use(
            &ctx,
            base_recv,
            "writeFuture",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_some()
    );
    assert!(
        select_field_for_use(
            &ctx,
            base_recv,
            "writeFuture",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Reference,
        )
        .is_some()
    );
    assert!(
        select_field_for_use(
            &ctx,
            base_recv,
            "writeFuture",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Write,
        )
        .is_none()
    );

    // `@get:SinceKotlin("2.1")`: blocked for Read at 2.0, available for Write/Reference.
    assert!(
        select_field_for_use(
            &ctx,
            base_recv,
            "readFuture",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );
    assert!(
        select_field_for_use(
            &ctx,
            base_recv,
            "readFuture",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Write,
        )
        .is_some()
    );

    // `@SinceKotlin("2.1")` on property blocks every use site; private + unavailable gives no hidden fallback.
    assert!(
        select_field_for_use(
            &ctx,
            base_recv,
            "allFuture",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );
    assert!(
        select_field_for_use(
            &ctx,
            base_recv,
            "privateFuture",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );

    // Unavailable overriding property in `SubApi` SHADOWS `BaseApi.shadowed` rather than falling back to it.
    assert!(
        select_field_for_use(
            &ctx,
            base_recv,
            "shadowed",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_some()
    );
    assert!(
        select_field_for_use(
            &ctx,
            sub_recv,
            "shadowed",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );
}

#[test]
fn select_field_reads_kotlin_multifile_facade_properties_from_java() {
    let mut db = setup_db();
    let (part1, _) = db.add_kotlin(
        "@file:JvmName(\"Config\")\n\
         @file:JvmMultifileClass\n\
         package cfg\n\
         @JvmField val host: String = \"localhost\"\n",
    );
    db.add_kotlin(
        "@file:JvmName(\"Config\")\n\
         @file:JvmMultifileClass\n\
         package cfg\n\
         @JvmField val port: Int = 8080\n",
    );
    let (java_sf, _) = db.add_java(
        "package app;\n\
         public class Reader {\n\
             void read() {}\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), java_sf, 0, 0);
    let facade = source_facade(db.db(), part1).expect("Config facade");
    let recv = applied_ty(db.db(), facade, &[], Nullability::NotNull);

    assert!(select_field(&ctx, recv, "host", FieldScope::Any).is_some());
    assert!(select_field(&ctx, recv, "port", FieldScope::Any).is_some());
}

#[test]
fn select_field_on_receiver_for_use_prefers_var_then_more_specific_type_across_bounds() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         interface NarrowVal {\n\
             val item: String\n\
         }\n\
         interface WideVar {\n\
             var item: Any\n\
         }\n\
         interface WideVal {\n\
             val value: Any\n\
         }\n\
         interface SpecificVal {\n\
             val value: String\n\
         }\n\
         class HiddenOnly {\n\
             private val secret: Int = 1\n\
         }\n\
         class VisibleOnly {\n\
             val secret: Int = 2\n\
         }\n\
         class WithCompanion {\n\
             companion object {\n\
                 val tag: String = \"c\"\n\
             }\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 7, 0);
    let narrow_val = resolve_class(db.db(), "p", "NarrowVal");
    let wide_var = resolve_class(db.db(), "p", "WideVar");
    let wide_val = resolve_class(db.db(), "p", "WideVal");
    let specific_val = resolve_class(db.db(), "p", "SpecificVal");
    let hidden_only = resolve_class(db.db(), "p", "HiddenOnly");
    let visible_only = resolve_class(db.db(), "p", "VisibleOnly");
    let with_comp = resolve_class(db.db(), "p", "WithCompanion");

    let narrow_ty = applied_ty(db.db(), narrow_val, &[], Nullability::NotNull);
    let wide_var_ty = applied_ty(db.db(), wide_var, &[], Nullability::NotNull);
    let wide_val_ty = applied_ty(db.db(), wide_val, &[], Nullability::NotNull);
    let spec_val_ty = applied_ty(db.db(), specific_val, &[], Nullability::NotNull);
    let hidden_ty = applied_ty(db.db(), hidden_only, &[], Nullability::NotNull);
    let visible_ty = applied_ty(db.db(), visible_only, &[], Nullability::NotNull);

    // `var` beats `val` even when `val` has a more specific read type, in either order.
    let inter_val_var = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([narrow_ty, wide_var_ty])),
        Nullability::NotNull,
    );
    let hit_var1 = select_field_on_receiver_for_use(
        &ctx,
        inter_val_var,
        "item",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("var wins over val");
    assert_eq!(hit_var1.owner, wide_var);

    let inter_var_val = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([wide_var_ty, narrow_ty])),
        Nullability::NotNull,
    );
    let hit_var2 = select_field_on_receiver_for_use(
        &ctx,
        inter_var_val,
        "item",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("var wins over val reversed");
    assert_eq!(hit_var2.owner, wide_var);

    // Between two `val`s, the more specific covariant subtype wins regardless of bound order.
    let inter_wide_spec = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([wide_val_ty, spec_val_ty])),
        Nullability::NotNull,
    );
    let hit_spec1 = select_field_on_receiver_for_use(
        &ctx,
        inter_wide_spec,
        "value",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("specific subtype wins");
    assert_eq!(hit_spec1.owner, specific_val);

    let inter_spec_wide = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([spec_val_ty, wide_val_ty])),
        Nullability::NotNull,
    );
    let hit_spec2 = select_field_on_receiver_for_use(
        &ctx,
        inter_spec_wide,
        "value",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("specific subtype wins reversed");
    assert_eq!(hit_spec2.owner, specific_val);

    // Accessible second bound beats hidden first bound; all-hidden falls back to hidden.
    let inter_hidden_vis = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([hidden_ty, visible_ty])),
        Nullability::NotNull,
    );
    let hit_vis = select_field_on_receiver_for_use(
        &ctx,
        inter_hidden_vis,
        "secret",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("visible bound beats hidden");
    assert_eq!(hit_vis.owner, visible_only);
    assert!(!hit_vis.hidden);

    let hit_hidden = select_field_on_receiver_for_use(
        &ctx,
        hidden_ty,
        "secret",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("hidden fallback");
    assert_eq!(hit_hidden.owner, hidden_only);
    assert!(hit_hidden.hidden);

    // Companion object narrows `StaticOnly` to `InstanceOnly` in Kotlin.
    let comp_tid = companion_type_id(db.db(), with_comp).expect("companion");
    let comp_ty = applied_ty(db.db(), comp_tid, &[], Nullability::NotNull);
    let comp_hit = select_field_on_receiver_for_use(
        &ctx,
        comp_ty,
        "tag",
        FieldScope::StaticOnly,
        KotlinApiUseSite::Read,
    )
    .expect("companion property under StaticOnly");
    assert_eq!(comp_hit.owner, comp_tid);

    // Flexible type reads through its lower bound.
    let flex = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: visible_ty,
            upper: applied_ty(db.db(), visible_only, &[], Nullability::Nullable),
        },
        Nullability::NotNull,
    );
    let flex_hit = select_field_on_receiver_for_use(
        &ctx,
        flex,
        "secret",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("flexible receiver");
    assert_eq!(flex_hit.owner, visible_only);
}

#[test]
fn select_field_on_receiver_for_use_returns_first_match_for_java_intersection() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public interface FirstIface { int FLAG = 1; }\n\
         public interface SecondIface { int FLAG = 2; }\n\
         public class Host {\n\
             void check() {}\n\
         }\n",
    );
    let (java_sf, _) = db.add_java(
        "package p;\n\
         public class Runner {\n\
             void go() {}\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), java_sf, 0, 0);
    let first = resolve_class(db.db(), "p", "FirstIface");
    let second = resolve_class(db.db(), "p", "SecondIface");
    let inter = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([
            applied_ty(db.db(), first, &[], Nullability::NotNull),
            applied_ty(db.db(), second, &[], Nullability::NotNull),
        ])),
        Nullability::NotNull,
    );
    let hit = select_field_on_receiver_for_use(
        &ctx,
        inter,
        "FLAG",
        FieldScope::Any,
        KotlinApiUseSite::Read,
    )
    .expect("Java intersection hit");
    assert_eq!(hit.owner, first);
    assert!(!hit.hidden);
}

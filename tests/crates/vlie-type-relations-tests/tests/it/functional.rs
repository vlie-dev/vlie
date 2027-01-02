// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for [`vlie_type_relations::functional`]: SAM rules,
//! functional-interface classification, override-equivalence merging, object
//! method filtering, cycle handling, and cross-language JVM overrides.

use std::collections::BTreeMap;

use vlie_core::{KotlinCompilerVersion, KotlinVersion, Language, TargetPlatform, TargetVersions};
use vlie_declaration_index::{
    ClassViewKey, companion_type_id_in, declared_nested_type_id_in, kotlin_builtin_type_id,
    resolve_type_id_in_view, type_decl_in,
};
use vlie_salsa::{
    Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FqName, TestDb, TypeId,
};
use vlie_type_relations::functional::{
    FunctionalShape, SamRule, SamTarget, functional_shape, is_functional_interface,
    redeclares_object_method, sam_target,
};

const ALL_RULES: [SamRule; 3] = [SamRule::Java, SamRule::Kotlin, SamRule::KotlinUnsealed];
const KOTLIN_RULES: [SamRule; 2] = [SamRule::Kotlin, SamRule::KotlinUnsealed];

/// Seed minimal `java.lang` and `java.util` declarations so Java signatures
/// mentioning `Object`, `String`, boxed wrappers, and `List<E>` resolve cleanly
/// without requiring a JDK archive on the classpath.
fn add_java_core_stubs(db: &mut TestDb) {
    for src in [
        "package java.lang; public class Object {}",
        "package java.lang; public final class String {}",
        "package java.lang; public final class Boolean {}",
        "package java.lang; public final class Byte {}",
        "package java.lang; public final class Short {}",
        "package java.lang; public final class Integer {}",
        "package java.lang; public final class Long {}",
        "package java.lang; public final class Float {}",
        "package java.lang; public final class Double {}",
        "package java.lang; public final class Character {}",
        "package java.util; public interface List<E> {}",
    ] {
        db.add_java(src);
    }
}

fn resolve<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, pkg: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_in_view(db, view, pkg, name)
        .unwrap_or_else(|| panic!("expected type `{pkg}.{name}` to resolve"))
}

fn member_index_named<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
    arity: usize,
) -> u32 {
    let decl = type_decl_in(db, view, owner);
    decl.members(db)
        .iter()
        .find(|m| {
            m.name.as_str() == name && decl.member_param_count(db, m.member_index) == Some(arity)
        })
        .unwrap_or_else(|| panic!("expected member `{name}` with arity {arity}"))
        .member_index
}

fn assert_all_rules<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
    expected_shape: Option<&FunctionalShape<'db>>,
    expected_target: SamTarget,
    label: &str,
) {
    let expected_bool = expected_shape.map(|s| matches!(s, FunctionalShape::Functional { .. }));
    assert_eq!(
        is_functional_interface(db, view, tid),
        expected_bool,
        "is_functional_interface: {label}",
    );
    for rule in ALL_RULES {
        assert_eq!(
            functional_shape(db, view, tid, rule).as_ref(),
            expected_shape,
            "functional_shape ({rule:?}): {label}",
        );
        assert_eq!(
            sam_target(db, view, tid, rule),
            expected_target,
            "sam_target ({rule:?}): {label}",
        );
    }
}

mod admission;
mod methods;
mod overrides;

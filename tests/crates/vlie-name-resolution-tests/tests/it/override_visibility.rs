// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The visibility a Kotlin override without a modifier has in its class file:
//! that of the member it overrides, found through the resolved supertypes
//! (REQ-6216).

// The projection resolves through the entry this crate submits.
use vlie_name_resolution as _;

use std::sync::Arc;

use vlie_item_tree::{Item, MemberItem, Visibility};
use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;

/// The projected visibility of each method of `Impl` in `kotlin`, with
/// `java` beside it.
fn projected(kotlin: &str, java: &str) -> Vec<(String, Visibility)> {
    projected_over(&[java], &[], kotlin, &[])
}

/// [`projected`] with several Java and further Kotlin files, and the
/// fixture jars `jars` on the classpath.
fn projected_over(
    java: &[&str],
    others: &[&str],
    kotlin: &str,
    jars: &[&str],
) -> Vec<(String, Visibility)> {
    let mut db = TestDb::new();
    for source in java {
        db.add_java(source);
    }
    for source in others {
        db.add_kotlin(source);
    }
    let (file, _) = db.add_kotlin(kotlin);
    db.seal_workspace();
    let jars: Vec<JarEntry> = jars
        .iter()
        .map(|name| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../vlie-binary-library-tests/tests/fixtures")
                .join(name);
            let hash = *vlie_runtime::hash_classpath_entry_cached(&path)
                .expect("a readable fixture jar")
                .as_bytes();
            JarEntry::new(path, hash)
        })
        .collect();
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    let projection = vlie_declarations_kotlin::jvm_projection::jvm_projection(db.db(), file);
    projection
        .tree
        .items
        .iter()
        .find_map(|item| match item {
            Item::Class(class) if class.name.as_ref().is_some_and(|n| n.as_str() == "Impl") => {
                Some(class)
            }
            _ => None,
        })
        .expect("a class Impl")
        .members
        .iter()
        .filter_map(|member| match member {
            MemberItem::Method(f) => Some((f.name.to_string(), f.visibility)),
            _ => None,
        })
        .collect()
}

fn named(members: &[(&str, Visibility)]) -> Vec<(String, Visibility)> {
    members
        .iter()
        .map(|(name, visibility)| ((*name).to_string(), *visibility))
        .collect()
}

#[test]
fn a_private_or_static_member_is_not_overridden() {
    let visibility = projected(
        r#"
        abstract class Base : p.Parent() {
            private fun run(x: Int) {}
            open fun run() {}
            private val title: String = ""
            private fun getTitle(x: Int): String = ""
        }
        interface Titled { val title: String }
        class Impl : Base(), Titled {
            override fun run() {}
            override val title: String = ""
            override fun go(x: Int) {}
        }
        "#,
        "package p; public class Parent { static public void go(int x) {} }",
    );
    assert_eq!(
        visibility,
        named(&[
            ("run", Visibility::Public),
            ("getTitle", Visibility::Public),
            ("go", Visibility::Public),
        ])
    );
}

#[test]
fn the_overload_with_the_same_erased_parameters_decides() {
    let visibility = projected(
        r#"
        import java.util.Date as Day
        abstract class Base<T> : p.Parent<String>() {
            open fun a(x: Int) {}
            protected open fun a(x: T) {}
            open fun b(x: List<T>) {}
            protected open fun b(x: Array<T>) {}
            open fun <R> c(x: R, y: Int) {}
            protected open fun <R : CharSequence> c(x: R) {}
            open fun d(x: Day) {}
            protected open fun d(x: java.sql.Date) {}
            open fun e(x: Int) {}
            protected open fun e(vararg x: Int) {}
            open fun String.f() {}
            protected open fun f(x: String) {}
        }
        class Impl : Base<Long>() {
            override fun a(x: Long) {}
            override fun b(x: Array<Long>) {}
            override fun <R : CharSequence> c(x: R) {}
            override fun d(x: java.sql.Date) {}
            override fun e(vararg x: Int) {}
            override fun f(x: String) {}
            override fun g(x: String, y: IntArray) {}
        }
        "#,
        "package p; public class Parent<E> {
            public void g(int x) {}
            protected void g(E x, int... y) {}
        }",
    );
    let names: Vec<_> = visibility.iter().map(|(n, v)| (n.as_str(), *v)).collect();
    for (name, found) in names {
        assert_eq!(found, Visibility::Protected, "{name}");
    }
    assert_eq!(visibility.len(), 7);
}

#[test]
fn the_widest_overridden_member_decides() {
    let visibility = projected(
        r#"
        abstract class Narrow { protected open fun both() {} }
        interface Wide { fun both() }
        class Impl : Narrow(), Wide { override fun both() {} }
        "#,
        "class Unused {}",
    );
    assert_eq!(visibility, named(&[("both", Visibility::Public)]));
}

/// Overrides of `lib.overrides`, each of a `protected` member declared
/// after a `public` one of its name.
const OVERRIDES: &str = r#"
    import lib.overrides.Base
    import lib.overrides.Cell
    class Impl : Base() {
        override fun boxed(x: Int?) {}
        override fun primitive(x: Int) {}
        override suspend fun load(x: Int) {}
        override val label: String = ""
        context(a: String)
        override fun Int.mix(b: Long) {}
        override fun fill(x: Array<*>) {}
        override fun drain(x: Array<in String>) {}
        override fun on(action: (String) -> Unit) {}
    }
    class Numbers : Cell<Int>() {
        override fun set(x: Int) {}
    }
"#;

fn assert_all_protected(visibility: &[(String, Visibility)], count: usize) {
    for (name, found) in visibility {
        assert_eq!(*found, Visibility::Protected, "{name}");
    }
    assert_eq!(visibility.len(), count, "{visibility:?}");
}

#[test]
fn a_source_overload_is_told_apart_by_its_jvm_shape() {
    let base = include_str!(
        "../../../vlie-binary-library-tests/tests/fixtures/kotlin-overrides/Overrides.kt"
    );
    let visibility = projected_over(&[], &[base], OVERRIDES, &[]);
    assert_all_protected(&visibility, 8);
    let numbers = OVERRIDES.replace("class Impl", "class Other");
    let numbers = numbers.replace("class Numbers", "class Impl");
    assert_all_protected(&projected_over(&[], &[base], &numbers, &[]), 1);
}

#[test]
fn a_compiled_overload_is_told_apart_by_its_metadata() {
    let jars = ["stdlib-slice.jar", "kotlin-overrides.jar"];
    let visibility = projected_over(&[], &[], OVERRIDES, &jars);
    assert_all_protected(&visibility, 8);
    let numbers = OVERRIDES.replace("class Impl", "class Other");
    let numbers = numbers.replace("class Numbers", "class Impl");
    assert_all_protected(&projected_over(&[], &[], &numbers, &jars), 1);
}

#[test]
fn suspend_context_and_extension_members_keep_to_their_own() {
    let visibility = projected(
        r#"
        abstract class Base {
            open suspend fun run(x: Int) {}
            protected open fun run(x: Long) {}
            open fun String.ext() {}
            protected open fun ext(x: String) {}
            context(a: Long) open fun tie(b: Int) {}
            protected open fun tie(a: Long, b: Int) {}
            open suspend fun stop() {}
            protected open fun halt() {}
        }
        class Impl : Base() {
            override fun run(x: Long) {}
            override fun ext(x: String) {}
            override fun tie(a: Long, b: Int) {}
            override fun halt() {}
            override fun stop() {}
        }
        "#,
        "class Unused {}",
    );
    let (stop, others) = visibility.split_last().unwrap();
    // Only a `suspend` member is overridden by one, so this overrides none.
    assert_eq!(*stop, ("stop".to_owned(), Visibility::Public));
    assert_all_protected(others, 4);
}

#[test]
fn a_java_parameter_is_read_as_kotlin_sees_it() {
    let java = [
        "package p; import java.util.List; public class Parent {
            public void exact(Integer x) {}
            protected void exact(int x) {}
            protected void boxed(Integer x) {}
            public void call(Object x) {}
            protected void call(kotlin.jvm.functions.Function1<String, Object> f) {}
        }",
        "package p; public class Mid extends Bounded {}",
    ];
    let bounded = "package p
        abstract class Bounded<T : CharSequence> {
            open fun take(x: Any) {}
            protected open fun take(x: T) {}
        }";
    let visibility = projected_over(
        &java,
        &[bounded],
        r#"
        class Impl : p.Parent() {
            override fun exact(x: Int) {}
            override fun boxed(x: Int) {}
            override fun call(f: (String) -> Any) {}
        }
        "#,
        &[],
    );
    assert_all_protected(&visibility, 3);
    let raw = projected_over(
        &java,
        &[bounded],
        "class Impl : p.Mid() { override fun take(x: CharSequence) {} }",
        &[],
    );
    assert_all_protected(&raw, 1);
}

#[test]
fn a_static_member_of_the_same_signature_is_passed_over() {
    let visibility = projected_over(
        &["package p; public interface Statics { static void go(String x) {} }"],
        &[],
        r#"
        abstract class Base { protected open fun go(x: String) {} }
        class Impl : Base(), p.Statics { override fun go(x: String) {} }
        "#,
        &[],
    );
    assert_eq!(visibility, named(&[("go", Visibility::Protected)]));
}

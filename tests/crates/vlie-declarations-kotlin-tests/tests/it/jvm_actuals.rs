// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members an `actual` declaration has for the defaults that only its
//! `expect` declaration writes.

use std::collections::BTreeMap;

use vlie_salsa::{Compilation, CompilationId, FileCompilations, TestDb};

use crate::jvm_view::View;

fn id(name: &str) -> CompilationId {
    CompilationId {
        module: "app".into(),
        name: name.into(),
    }
}

/// `actual` in the source set `jvm`, which refines `common`, the one of
/// `expect`, when `refines` says so.
fn view(expect: &str, actual: &str, refines: bool) -> View {
    let mut db = TestDb::new();
    let common = db.add_kotlin(expect).1;
    let (file, jvm) = db.add_kotlin(actual);
    db.seal_workspace();
    let parents = if refines {
        vec![id("common")]
    } else {
        Vec::new()
    };
    let compilations = FileCompilations::builder(
        BTreeMap::from([(common, id("common")), (jvm, id("jvm"))]),
        BTreeMap::from([
            (id("common"), Compilation::default()),
            (
                id("jvm"),
                Compilation {
                    kmp_depends_on: parents.into_iter().collect(),
                    ..Default::default()
                },
            ),
        ]),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(compilations);
    View { db, file }
}

const EXPECT: &str = "
package p
expect class Config(a: Int = 1, b: String = \"x\") {
    fun m(a: Int = 1)
    fun m(a: String)
}
expect class Partly(a: Int, b: String = \"x\")
expect class Outer { class Inner(a: Int = 1) }
expect class Plain(a: Int = 1)
expect class Bare
expect fun top(a: Int = 1)
expect fun <T> T.extended(a: Int, b: Int = 1)
";

const ACTUAL: &str = "
package p
actual class Config @JvmOverloads actual constructor(a: Int, b: String) {
    @JvmOverloads actual fun m(a: Int) {}
    @JvmOverloads actual fun m(a: String) {}
}
actual class Partly @JvmOverloads actual constructor(a: Int, b: String)
actual class Outer { actual class Inner actual constructor(a: Int) }
actual class Plain actual constructor(a: Int)
actual class Bare(a: Int)
class Near @JvmOverloads constructor(a: Int)
@JvmOverloads actual fun top(a: Int) {}
@JvmOverloads actual fun <T> T.extended(a: Int, b: Int) {}
@JvmOverloads fun near(a: Int) {}
";

#[test]
fn an_actual_declaration_has_the_defaults_of_its_expect_one() {
    let view = view(EXPECT, ACTUAL, true);
    view.assert_members(
        "Config",
        &[
            "public Config(int, String)",
            "public Config(int)",
            "public Config()",
            "public final void m(int)",
            "public final void m()",
            "public final void m(String)",
        ],
    );
    view.assert_members(
        "Partly",
        &["public Partly(int, String)", "public Partly(int)"],
    );
    view.assert_members("Outer.Inner", &["public Inner(int)", "public Inner()"]);
    view.assert_members("Plain", &["public Plain(int)", "public Plain()"]);
    view.assert_members("Bare", &["public Bare(int)"]);
    view.assert_members("Near", &["public Near(int)"]);
    let facade = vlie_declaration_index::decl_queries::source_facade_name(view.db.db(), view.file)
        .expect("the file has top-level functions");
    view.assert_members(
        &facade,
        &[
            "public static final void top(int)",
            "public static final void top()",
            "public static final <T> void extended(T, int, int)",
            "public static final <T> void extended(T, int)",
            "public static final void near(int)",
        ],
    );
}

/// A source set that refines nothing has no `expect` declaration to fulfill.
#[test]
fn an_actual_declaration_of_another_source_set_has_its_own_defaults() {
    let view = view(EXPECT, ACTUAL, false);
    view.assert_members(
        "Config",
        &[
            "public Config(int, String)",
            "public final void m(int)",
            "public final void m(String)",
        ],
    );
    view.assert_members("Plain", &["public Plain(int)"]);
}

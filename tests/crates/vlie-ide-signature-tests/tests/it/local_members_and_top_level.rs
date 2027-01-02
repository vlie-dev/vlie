// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `members.rs` and `top_level.rs`: local classes declaring
//! Kotlin extension methods, local classes mixing fields/properties with
//! methods and constructors, top-level Kotlin functions via import aliases,
//! filtering out same-named top-level properties and typealiases, and
//! deduplicating duplicate imports with own-package declarations.

use vlie_core::Language::{Java, Kotlin};
use vlie_salsa::AvailabilityLevel::FullSemantic;

use crate::common::{active_summary, ordered_labels, single_help, sorted_labels, workspace_help};

#[test]
fn local_class_declaring_kotlin_extension_method_lists_extension_signature() {
    let source = "\
class Tag
fun outer() {
    class Local {
        fun Tag.mark(level: Int) {}
        fun Tag.mark(level: Int, note: String) {}
        fun run(t: Tag) {
            t.mark(1, |\"ok\")
        }
    }
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("local class extension method");
    assert_eq!(
        sorted_labels(&help),
        vec!["mark(level: Int)", "mark(level: Int, note: String)"]
    );
    assert_eq!(
        active_summary(&help),
        ("mark(level: Int, note: String)", Some(1))
    );
}

#[test]
fn local_kotlin_class_mixing_properties_methods_and_constructors_keeps_indices() {
    let source = "\
fun outer() {
    class Local(val seed: Int) {
        val alpha: String = \"a\"
        var beta: Int = 0
        fun compute(x: Int): Int = x + seed
        val gamma: Boolean = true
        fun compute(x: Int, y: String): Int = x
        constructor(seed: Int, label: String) : this(seed)
        fun use() {
            compute(1, |\"b\")
        }
    }
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("local class mixed members");
    assert_eq!(
        sorted_labels(&help),
        vec!["compute(x: Int)", "compute(x: Int, y: String)"]
    );
    assert_eq!(
        active_summary(&help),
        ("compute(x: Int, y: String)", Some(1))
    );

    let ctor_source = "\
fun outer() {
    class Local(val seed: Int) {
        val alpha: String = \"a\"
        fun helper() {}
        constructor(seed: Int, label: String) : this(seed)
    }
    Local(1, |\"hi\")
}
";
    let ctor_help = single_help(FullSemantic, Kotlin, ctor_source).expect("local class ctors");
    assert_eq!(
        sorted_labels(&ctor_help),
        vec!["Local(seed: Int)", "Local(seed: Int, label: String)"]
    );
    assert_eq!(
        active_summary(&ctor_help),
        ("Local(seed: Int, label: String)", Some(1))
    );
}

#[test]
fn local_java_class_mixing_fields_and_methods_keeps_member_indices() {
    let source = "\
class Host {
    void outer() {
        class Local {
            int firstField = 1;
            String secondField = \"s\";
            Local(int a) {}
            Local(int a, String b) {}
            long thirdField = 2L;
            void work(int x) {}
            void work(int x, boolean flag) {}
            void run() {
                work(1, |true);
            }
        }
    }
}
";
    let help = single_help(FullSemantic, Java, source).expect("Java local class mixed members");
    assert_eq!(
        sorted_labels(&help),
        vec!["work(int x)", "work(int x, boolean flag)"]
    );
    assert_eq!(
        active_summary(&help),
        ("work(int x, boolean flag)", Some(1))
    );
}

#[test]
fn anonymous_kotlin_object_mixing_properties_and_methods_lists_overloads() {
    let source = "\
fun outer() {
    val obj = object {
        val count: Int = 1
        fun emit(a: Int) {}
        val name: String = \"x\"
        fun emit(a: Int, b: String) {}
        fun go() {
            emit(1, |\"y\")
        }
    }
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("anonymous object mixed members");
    assert_eq!(
        sorted_labels(&help),
        vec!["emit(a: Int)", "emit(a: Int, b: String)"]
    );
    assert_eq!(active_summary(&help), ("emit(a: Int, b: String)", Some(1)));
}

#[test]
fn top_level_kotlin_function_via_import_alias_lists_all_overloads() {
    let lib = "\
package p
fun go(a: Int) {}
fun go(a: Int, b: String) {}
";
    let caller = "\
package q
import p.go as run
fun caller() {
    run(1, |\"x\")
}
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Lib.kt", lib, Kotlin)],
        "src/q/Caller.kt",
        caller,
        Kotlin,
    )
    .expect("aliased top-level function");
    assert_eq!(
        sorted_labels(&help),
        vec!["go(a: Int)", "go(a: Int, b: String)"]
    );
    assert_eq!(active_summary(&help), ("go(a: Int, b: String)", Some(1)));
}

#[test]
fn top_level_extension_function_via_import_alias_is_found() {
    let lib = "\
package p
class Item
fun Item.describe(verbose: Boolean) {}
fun Item.describe(verbose: Boolean, prefix: String) {}
";
    let caller = "\
package q
import p.Item
import p.describe as show
fun caller(item: Item) {
    item.show(true, |\"->\")
}
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Lib.kt", lib, Kotlin)],
        "src/q/Caller.kt",
        caller,
        Kotlin,
    )
    .expect("aliased top-level extension");
    assert_eq!(
        sorted_labels(&help),
        vec![
            "describe(verbose: Boolean)",
            "describe(verbose: Boolean, prefix: String)",
        ]
    );
    assert_eq!(
        active_summary(&help),
        ("describe(verbose: Boolean, prefix: String)", Some(1))
    );
}

#[test]
fn top_level_lookup_filters_out_same_named_property_and_typealias() {
    let decls = "\
package p
val probe: Int = 1
typealias probeAlias = String
fun probe(x: Int) {}
fun probe(x: Int, y: String) {}
";
    let caller = "\
package q
import p.probe
fun caller() {
    probe(1, |\"z\")
}
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Decls.kt", decls, Kotlin)],
        "src/q/Caller.kt",
        caller,
        Kotlin,
    )
    .expect("top-level function ignoring same-named property");
    assert_eq!(
        sorted_labels(&help),
        vec!["probe(x: Int)", "probe(x: Int, y: String)"]
    );
    assert_eq!(active_summary(&help), ("probe(x: Int, y: String)", Some(1)));

    // Calling a top-level non-function property alone yields no function overload.
    let prop_only = "\
package q
import p.probeAlias
fun caller() {
    probeAlias(|)
}
";
    let alias_help = workspace_help(
        FullSemantic,
        &[("src/p/Decls.kt", decls, Kotlin)],
        "src/q/Caller.kt",
        prop_only,
        Kotlin,
    );
    assert_eq!(
        alias_help, None,
        "typealias to non-callable class must not leak a top-level function"
    );
}

#[test]
fn duplicate_import_and_own_package_deduplicates_top_level_overloads() {
    let sibling = "\
package p
fun work(a: Int) {}
fun work(a: Int, b: String) {}
";
    let caller = "\
package p
import p.work
import p.*
fun caller() {
    work(|1)
}
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Sibling.kt", sibling, Kotlin)],
        "src/p/Caller.kt",
        caller,
        Kotlin,
    )
    .expect("deduplicated own-package + imports");
    assert_eq!(
        sorted_labels(&help),
        vec!["work(a: Int)", "work(a: Int, b: String)"],
        "each overload must appear exactly once despite own-package + named + star import"
    );
}

#[test]
fn unimported_other_package_top_level_function_is_not_found() {
    let lib = "\
package p
fun hidden(a: Int) {}
";
    let caller = "\
package q
fun caller() {
    hidden(|1)
}
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Lib.kt", lib, Kotlin)],
        "src/q/Caller.kt",
        caller,
        Kotlin,
    );
    assert_eq!(help, None, "unimported package function must not be shown");
}

#[test]
fn star_import_and_package_qualified_top_level_calls_work() {
    let lib = "\
package p.sub
fun compute(n: Int) {}
fun compute(n: Int, scale: Long) {}
";
    let star_caller = "\
package q
import p.sub.*
fun caller() {
    compute(1, |2L)
}
";
    let star_help = workspace_help(
        FullSemantic,
        &[("src/p/sub/Lib.kt", lib, Kotlin)],
        "src/q/Star.kt",
        star_caller,
        Kotlin,
    )
    .expect("star import top-level call");
    assert_eq!(
        sorted_labels(&star_help),
        vec!["compute(n: Int)", "compute(n: Int, scale: Long)"]
    );
    assert_eq!(
        active_summary(&star_help),
        ("compute(n: Int, scale: Long)", Some(1))
    );

    let qualified_caller = "\
package q
fun caller() {
    p.sub.compute(1, |2L)
}
";
    let qual_help = workspace_help(
        FullSemantic,
        &[("src/p/sub/Lib.kt", lib, Kotlin)],
        "src/q/Qual.kt",
        qualified_caller,
        Kotlin,
    )
    .expect("package-qualified top-level call");
    assert_eq!(
        ordered_labels(&qual_help).len(),
        2,
        "expected both overloads for package-qualified call"
    );
    assert_eq!(
        active_summary(&qual_help),
        ("compute(n: Int, scale: Long)", Some(1))
    );
}

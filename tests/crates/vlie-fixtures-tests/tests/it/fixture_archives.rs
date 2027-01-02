// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `FixtureFile` archive, classpath, modulepath,
//! patch-module, patch-archive, and project-file classifiers (`fixture.rs`).

use vlie_core::Language;
use vlie_fixtures::{
    JAR_MANIFEST, class_path_jars, module_path_jars, patch_archives, patch_module_args,
    split_multi_file_fixture,
};

#[test]
fn class_path_class_decodes_class_and_kotlin_module_hex_and_rejects_bad_inputs() {
    let src = "\
// ===== file: classfiles/p/Test.class =====
CA FE BA BE
  00 00 00 41
// ===== file: classfiles/META-INF/lib.kotlin_module =====
00000002
// ===== file: classfiles/empty.class =====
   \t\r\n
// ===== file: classfiles/odd.class =====
caf
// ===== file: classfiles/nonhex.class =====
ca zz
// ===== file: classfiles/signed.class =====
+a
// ===== file: classfiles/p/Readme.txt =====
deadbeef
// ===== file: other/Test.class =====
cafebabe
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(
        files[0].class_path_class(),
        Some((
            "p/Test.class",
            vec![0xca, 0xfe, 0xba, 0xbe, 0x00, 0x00, 0x00, 0x41]
        ))
    );
    assert_eq!(
        files[1].class_path_class(),
        Some(("META-INF/lib.kotlin_module", vec![0x00, 0x00, 0x00, 0x02]))
    );
    assert_eq!(files[2].class_path_class(), Some(("empty.class", vec![])));
    assert_eq!(files[3].class_path_class(), None);
    assert_eq!(files[4].class_path_class(), None);
    assert_eq!(files[5].class_path_class(), None);
    assert_eq!(files[6].class_path_class(), None);
    assert_eq!(files[7].class_path_class(), None);
}

#[test]
fn prebuilt_jar_reads_hex_bytes_and_distinguishes_compiled_classpath_jars() {
    let src = "\
// ===== file: classpath/lib.jar =====
50 4b
0506
// ===== file: classpath/bad.jar =====
zz
// ===== file: classpath/nested/sub.jar =====
50 4b
// ===== file: classpath/lib/p/A.java =====
class A {}
// ===== file: classpath/not_a_jar.txt =====
50 4b
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(
        files[0].prebuilt_jar(),
        Some(("lib.jar", Some(vec![0x50, 0x4b, 0x05, 0x06])))
    );
    assert!(!files[0].is_project_file());
    assert!(!files[0].in_archive());

    assert_eq!(files[1].prebuilt_jar(), Some(("bad.jar", None)));
    assert!(!files[1].is_project_file());

    // A nested `.jar` under `classpath/<dir>/` is an entry of `<dir>`, not a prebuilt JAR.
    assert_eq!(files[2].prebuilt_jar(), None);
    assert_eq!(files[2].class_path_relative(), Some("sub.jar"));
    assert_eq!(files[3].prebuilt_jar(), None);
    assert_eq!(files[4].prebuilt_jar(), None);

    let cp_names: Vec<&str> = class_path_jars(&files)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(cp_names, vec!["lib", "nested"]);
}

#[test]
fn hexadecimal_decoding_rejects_signs_odd_nibbles_and_non_hex_characters() {
    let bytes = |text: &str| {
        let source = format!("// ===== file: classpath/lib.jar =====\n{text}");
        split_multi_file_fixture(&source, Language::Java)[0]
            .prebuilt_jar()
            .expect("prebuilt jar")
            .1
    };
    assert_eq!(bytes("0a F5\n"), Some(vec![0x0a, 0xf5]));
    assert_eq!(bytes("00ff\t12\r\n34"), Some(vec![0x00, 0xff, 0x12, 0x34]));
    for text in ["+5", "0a+5", "-5", "0", "0g", "0a1", "ab_cd"] {
        assert_eq!(bytes(text), None, "input: {text:?}");
    }
}

#[test]
fn class_path_resource_handles_java_class_kotlin_module_and_plain_resources() {
    let src = format!(
        "// ===== file: classpath/lib/p/A.java =====\nclass A {{}}\n\
         // ===== file: classpath/lib/p/B.class =====\nca fe\n\
         // ===== file: classpath/lib/p/Bad.class =====\nnot-hex\n\
         // ===== file: classpath/lib/META-INF/lib.kotlin_module =====\n01 02\n\
         // ===== file: classpath/lib/{JAR_MANIFEST} =====\nMulti-Release: true\n\
         // ===== file: plain/META-INF/services/Foo =====\nimpl.Foo\n"
    );
    let files = split_multi_file_fixture(&src, Language::Java);
    assert_eq!(JAR_MANIFEST, "META-INF/MANIFEST.MF");
    assert_eq!(files[0].class_path_resource(), None);
    assert_eq!(files[1].class_path_resource(), Some(vec![0xca, 0xfe]));
    assert_eq!(files[2].class_path_resource(), None);
    assert_eq!(files[3].class_path_resource(), Some(vec![0x01, 0x02]));
    assert_eq!(
        files[4].class_path_resource(),
        Some(b"Multi-Release: true\n".to_vec())
    );
    assert_eq!(files[5].class_path_resource(), None);
}

#[test]
fn is_project_file_excludes_sources_classfiles_kotlin_modules_archives_and_prebuilt_jars() {
    let src = "\
// ===== file: lombok.config =====
config.stopBubbling = true
// ===== file: META-INF/services/p.Spi =====
p.Impl
// ===== file: A.java =====
class A {}
// ===== file: B.kt =====
class B
// ===== file: c.kts =====
val c = 1
// ===== file: classfiles/p/A.class =====
cafebabe
// ===== file: classfiles/META-INF/lib.kotlin_module =====
00000002
// ===== file: modulepath/m/META-INF/MANIFEST.MF =====
Manifest-Version: 1.0
// ===== file: classpath/c/META-INF/MANIFEST.MF =====
Manifest-Version: 1.0
// ===== file: patcharchive/java.base/META-INF/services/S =====
p.S
// ===== file: classpath/pre.jar =====
504b0506
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert!(files[0].is_project_file(), "lombok.config");
    assert!(files[1].is_project_file(), "META-INF/services/p.Spi");
    for (index, label) in [
        (2, "A.java"),
        (3, "B.kt"),
        (4, "c.kts"),
        (5, "classfiles/p/A.class"),
        (6, "classfiles/META-INF/lib.kotlin_module"),
        (7, "modulepath manifest"),
        (8, "classpath manifest"),
        (9, "patcharchive service file"),
        (10, "prebuilt jar"),
    ] {
        assert!(
            !files[index].is_project_file(),
            "should not be project file: {label}"
        );
    }
    let unnamed = split_multi_file_fixture("plain", Language::Java);
    assert!(!unnamed[0].is_project_file());
}

#[test]
fn archive_accessors_classify_modulepath_classpath_patchmodule_and_patcharchive() {
    let src = "\
// ===== file: modulepath/modA/p/A.java =====
class A {}
// ===== file: classpath/cpB/q/B.java =====
class B {}
// ===== file: patchmodule/java.base/java/lang/Extra.java =====
class Extra {}
// ===== file: patcharchive/java.sql/java/sql/Patch.java =====
class Patch {}
// ===== file: App.java =====
class App {}
";
    let files = split_multi_file_fixture(src, Language::Java);

    assert_eq!(files[0].module_path_relative(), Some("p/A.java"));
    assert!(files[0].in_archive());
    assert_eq!(files[1].class_path_relative(), Some("q/B.java"));
    assert!(files[1].in_archive());
    assert!(!files[2].in_archive());
    assert_eq!(
        files[3].patch_archive_relative(),
        Some("java/sql/Patch.java")
    );
    assert!(files[3].in_archive());
    assert!(!files[4].in_archive());

    let mp: Vec<&str> = module_path_jars(&files)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let cp: Vec<&str> = class_path_jars(&files)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let pa: Vec<&str> = patch_archives(&files).into_iter().map(|(n, _)| n).collect();
    assert_eq!(mp, vec!["modA"]);
    assert_eq!(cp, vec!["cpB"]);
    assert_eq!(pa, vec!["java.sql"]);
    assert_eq!(
        patch_module_args(&files),
        vec!["--patch-module", "java.base=patchmodule/java.base"]
    );
}

#[test]
fn class_path_jars_and_patch_archives_group_entries_in_sorted_order() {
    let src = "\
// ===== file: classpath/zeta/Z.java =====
class Z {}
// ===== file: classpath/alpha/A1.java =====
class A1 {}
// ===== file: classpath/alpha/A2.java =====
class A2 {}
// ===== file: patcharchive/m.two/T.java =====
class T {}
// ===== file: patcharchive/m.one/O1.java =====
class O1 {}
// ===== file: patcharchive/m.one/O2.java =====
class O2 {}
// ===== file: Main.java =====
class Main {}
";
    let files = split_multi_file_fixture(src, Language::Java);

    let cp = class_path_jars(&files);
    assert_eq!(cp.len(), 2);
    assert_eq!(cp[0].0, "alpha");
    assert_eq!(
        cp[0]
            .1
            .iter()
            .filter_map(|f| f.class_path_relative())
            .collect::<Vec<_>>(),
        vec!["A1.java", "A2.java"]
    );
    assert_eq!(cp[1].0, "zeta");
    assert_eq!(cp[1].1.len(), 1);

    let patches = patch_archives(&files);
    assert_eq!(patches.len(), 2);
    assert_eq!(patches[0].0, "m.one");
    assert_eq!(
        patches[0]
            .1
            .iter()
            .filter_map(|f| f.patch_archive_relative())
            .collect::<Vec<_>>(),
        vec!["O1.java", "O2.java"]
    );
    assert_eq!(patches[1].0, "m.two");
    assert_eq!(patches[1].1.len(), 1);
}

#[test]
fn patch_module_args_deduplicates_and_sorts_by_module_name() {
    let src = "\
// ===== file: patchmodule/m.b/B1.java =====
class B1 {}
// ===== file: patchmodule/m.a/A1.java =====
class A1 {}
// ===== file: patchmodule/m.b/B2.java =====
class B2 {}
// ===== file: Main.java =====
class Main {}
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(
        patch_module_args(&files),
        vec![
            "--patch-module",
            "m.a=patchmodule/m.a",
            "--patch-module",
            "m.b=patchmodule/m.b",
        ]
    );
    assert!(patch_module_args(&[]).is_empty());
}

#[test]
fn module_path_jars_orders_by_requires_including_transitive_and_static_modifiers() {
    let src = "\
// ===== file: modulepath/app/module-info.java =====
module app {
    requires transitive mid;
    requires static leaf;
    requires java.logging;
}
// ===== file: modulepath/app/App.java =====
class App {}
// ===== file: modulepath/mid/module-info.java =====
module mid {
    requires static transitive leaf;
}
// ===== file: modulepath/leaf/module-info.java =====
module leaf {}
";
    let files = split_multi_file_fixture(src, Language::Java);
    let jars = module_path_jars(&files);
    let names: Vec<&str> = jars.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, vec!["leaf", "mid", "app"]);
    assert_eq!(jars[2].1.len(), 2);
}

#[test]
fn module_path_jars_ignores_commented_requires_and_breaks_cycles_by_name_order() {
    // `zeta` sorts after `alpha` lexicographically; if commented `requires alpha;`
    // were treated as a real edge, `alpha` and `zeta` would form a cycle and fall
    // back to lexicographical order `["alpha", "zeta"]`. Ignoring comments orders
    // `zeta` first because `alpha` requires `zeta`.
    let commented = "\
// ===== file: modulepath/zeta/module-info.java =====
module zeta {
    // requires alpha;
    /* requires alpha; */
}
// ===== file: modulepath/alpha/module-info.java =====
module alpha {
    requires zeta;
}
";
    let files = split_multi_file_fixture(commented, Language::Java);
    let names: Vec<&str> = module_path_jars(&files)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, vec!["zeta", "alpha"]);

    // A genuine cycle falls back deterministically to lexicographical name order.
    let cyclic = "\
// ===== file: modulepath/beta/module-info.java =====
module beta { requires alpha; }
// ===== file: modulepath/alpha/module-info.java =====
module alpha { requires beta; }
";
    let files = split_multi_file_fixture(cyclic, Language::Java);
    let names: Vec<&str> = module_path_jars(&files)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, vec!["alpha", "beta"]);
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Additional boundary and regression tests for `fixture.rs`.

use vlie_core::Language;
use vlie_fixtures::{
    build_modules, class_path_jars, declared_module, module_path_jars, patch_archives,
    patch_module_args, split_multi_file_fixture,
};

#[test]
fn declared_module_ignores_module_substrings_and_handles_annotations_and_crlf() {
    let src = "\
// ===== file: src/module-info.java =====\r\n\
// MODULE: :app ->\r\n\
@Deprecated\r\n\
// module fake.comment\r\n\
/* module fake.block */\r\n\
@SuppressWarnings(\"module\")\r\n\
open module com.example.app {\r\n\
    requires java.base;\r\n\
}\r\n\
// ===== file: other/module-info.java =====\r\n\
// MODULE: :sub ->\r\n\
// my_module moduleName\r\n\
module com.example.sub{}\r\n\
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(declared_module(&files, ":app"), Some("com.example.app"));
    assert_eq!(declared_module(&files, ":sub"), Some("com.example.sub"));
    assert_eq!(declared_module(&files, ":absent"), None);
}

#[test]
fn declared_module_matches_only_exact_module_info_segment_not_prefixes() {
    let src = "\
// ===== file: a/not_module-info.java =====
// MODULE: :m1 ->
module wrong.one {}
// ===== file: a/b/module-info.java =====
// MODULE: :m1 ->
module right.one {}
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(declared_module(&files, ":m1"), Some("right.one"));

    // Leading `import module java.base;` must not be mistaken for the module name.
    let with_import = "\
// ===== file: module-info.java =====
// MODULE: :m2 ->
import module java.base;
open module app.real {
    exports app.real;
}
";
    let import_files = split_multi_file_fixture(with_import, Language::Java);
    assert_eq!(declared_module(&import_files, ":m2"), Some("app.real"));
}

#[test]
fn split_multi_file_handles_crlf_without_trailing_newline_and_module_spacing() {
    let src = "// ===== file: A.java =====\r\n// MODULE:   :a  ->  :b , :c \r\nclass A {}";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name.as_deref(), Some("A.java"));
    assert_eq!(files[0].module_id.as_deref(), Some(":a"));
    assert_eq!(
        files[0].module_deps,
        Some(vec![":b".to_string(), ":c".to_string()])
    );
    assert_eq!(files[0].content, "class A {}\n");
    assert_eq!(files[0].first_line, 2);
}

#[test]
fn build_modules_uses_first_declaration_of_repeated_module_id_and_preserves_order() {
    let src = "\
// ===== file: A1.java =====
// MODULE: :base ->
class A1 {}
// ===== file: A2.java =====
// MODULE: :base -> :mid
class A2 {}
// ===== file: B1.java =====
// MODULE: :mid -> :base
class B1 {}
// ===== file: C1.java =====
// MODULE: :top -> :mid, :base
class C1 {}
";
    let files = split_multi_file_fixture(src, Language::Java);
    let ordered = build_modules(&files).expect("valid module graph");
    assert_eq!(
        ordered,
        vec![
            (":base", vec![]),
            (":mid", vec![":base"]),
            (":top", vec![":mid", ":base"]),
        ]
    );
}

#[test]
fn module_path_jars_handles_automatic_modules_external_requires_and_empty_list() {
    assert!(module_path_jars(&[]).is_empty());
    assert!(class_path_jars(&[]).is_empty());
    assert!(patch_archives(&[]).is_empty());

    let src = "\
// ===== file: modulepath/auto.lib/p/Auto.java =====
package p; public class Auto {}
// ===== file: modulepath/consumer/module-info.java =====
module consumer {
    requires java.sql;
    requires auto.lib;
    requires provider;
}
// ===== file: modulepath/provider/module-info.java =====
module provider {
    requires static auto.lib;
}
";
    let files = split_multi_file_fixture(src, Language::Java);
    let ordered = module_path_jars(&files);
    let names: Vec<&str> = ordered.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, vec!["auto.lib", "provider", "consumer"]);
}

#[test]
fn class_path_resource_supports_multi_release_versioned_class_and_manifest_entries() {
    let src = "\
// ===== file: classpath/mr/META-INF/MANIFEST.MF =====
Manifest-Version: 1.0
Multi-Release: true
// ===== file: classpath/mr/META-INF/versions/17/p/Api.class =====
CA FE BA BE 00 00 00 3D
// ===== file: classpath/mr/META-INF/versions/21/p/Api.java =====
package p; public class Api {}
// ===== file: classpath/mr/META-INF/services/p.Spi =====
p.Impl
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(
        files[0].class_path_resource(),
        Some(b"Manifest-Version: 1.0\nMulti-Release: true\n".to_vec())
    );
    assert_eq!(
        files[1].class_path_resource(),
        Some(vec![0xca, 0xfe, 0xba, 0xbe, 0x00, 0x00, 0x00, 0x3d])
    );
    assert_eq!(files[2].class_path_resource(), None);
    assert_eq!(files[3].class_path_resource(), Some(b"p.Impl\n".to_vec()));
}

#[test]
fn in_archive_is_false_for_sourcepath_classfiles_patchmodule_and_prebuilt_jars() {
    let src = "\
// ===== file: sourcepath/p/S.java =====
class S {}
// ===== file: classfiles/p/C.class =====
cafebabe
// ===== file: patchmodule/java.base/p/P.java =====
class P {}
// ===== file: classpath/pre.jar =====
504b0506
// ===== file: modulepath/only_file_no_slash =====
ignored
// ===== file: classpath/only_file_no_slash =====
ignored
// ===== file: patcharchive/only_file_no_slash =====
ignored
// ===== file: patchmodule/only_file_no_slash =====
ignored
";
    let files = split_multi_file_fixture(src, Language::Java);
    for file in &files {
        assert!(
            !file.in_archive(),
            "unexpected in_archive for {:?}",
            file.name
        );
    }
    assert_eq!(files[4].module_path_relative(), None);
    assert_eq!(files[5].class_path_relative(), None);
    assert_eq!(files[6].patch_archive_relative(), None);
    assert!(module_path_jars(&files).is_empty());
    assert!(class_path_jars(&files).is_empty());
    assert!(patch_archives(&files).is_empty());
    assert_eq!(
        patch_module_args(&files),
        vec!["--patch-module", "java.base=patchmodule/java.base"]
    );
}

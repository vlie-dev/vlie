// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which queries of the module model an edit runs again, and which keep
//! their result (REQ-9422).

use crate::archives::{Archives, ClassFile};
use crate::graphs::{CHAIN, edit, logged, repool};
use crate::project::{DiagnosticProject as _, Project};

/// A `module-info` edit computes again the checks of the files whose module
/// reaches the edited one over `requires`, and of no other file.
#[test]
fn a_descriptor_edit_checks_again_only_the_modules_that_depend_on_it() {
    let (mut project, log) = logged(&CHAIN);
    let paths = ["a/pa/A.java", "b/pb/B.java", "c/pc/C.java", "u/pu/U.java"];
    let checked = |project: &Project| {
        paths.map(|path| {
            project.module_diagnostics(path);
            log.runs(["module_diagnostics"])[0]
        })
    };
    assert_eq!(checked(&project), [1, 1, 1, 1]);
    assert_eq!(checked(&project), [0, 0, 0, 0]);
    for (path, text, expected) in [
        (
            "c/module-info.java",
            "module c { exports pc to b; }\n",
            [1, 1, 1, 0],
        ),
        (
            "b/module-info.java",
            "module b { requires c; exports pb; }\n",
            [1, 1, 0, 0],
        ),
        (
            "a/module-info.java",
            "module a { requires b; exports pa; }\n",
            [1, 0, 0, 0],
        ),
        (
            "v/module-info.java",
            "module v { exports pv; }\n",
            [0, 0, 0, 1],
        ),
    ] {
        edit(&mut project, path, text);
        assert_eq!(checked(&project), expected, "{text}");
    }
}

/// The module path's modules are read once for all the files that name it,
/// and again when the pool changes what its entries hold.
#[test]
fn a_module_path_is_read_once_until_its_archives_change() {
    let archives =
        Archives::new()
            .standard_jdk()
            .jar("auto.jar", None, &[ClassFile::class("auto/A")]);
    let pool = archives.entries.clone();
    let auto = archives.path("auto.jar");
    let source = "import auto.*;\nclass X {}\n";
    let (project, log) = logged(&[("one/X.java", source), ("two/X.java", source)]);
    let mut project = project
        .with_archives(archives)
        .javac(&["-p", "{lib}/auto.jar"]);
    let found = |project: &Project| {
        ["one/X.java", "two/X.java"].map(|path| project.module_diagnostics(path).len())
    };
    assert_eq!(found(&project), [1, 1], "auto isn't resolved");
    assert_eq!(log.runs(["module_path_modules"]), [1]);
    edit(&mut project, "one/X.java", "import auto.*;\nclass Y {}\n");
    assert_eq!(found(&project), [1, 1]);
    assert_eq!(log.runs(["module_path_modules"]), [0]);
    let without = pool
        .into_iter()
        .filter(|entry| entry.path != auto)
        .collect();
    repool(&mut project, without);
    assert_eq!(found(&project), [0, 0], "no module holds `auto`");
    assert_eq!(log.runs(["module_path_modules"]), [1]);
}

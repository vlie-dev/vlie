// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sibling compilations of one build module read source path classes through
//! their own source paths alone, from the project model to the diagnostics
//! (REQ-9509, REQ-6836).

use std::path::Path;

use vlie_salsa::{AvailabilityLevel, FileId, VlieDatabase};
use vlie_vfs::Vfs;

const SETUP: &str = "source path fixture";

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().expect(SETUP)).expect(SETUP);
    std::fs::write(path, text).expect(SETUP);
}

/// A module of `compilations`, each a name, the names it depends on and its
/// own javac arguments as JSON, if any; each compiles `app/<name>` and the
/// module's own source path is `app/first`, then `app/second`.
fn module(root: &Path, compilations: &[(&str, &str, Option<&str>)]) {
    let roots: Vec<String> = compilations
        .iter()
        .map(|(name, ..)| format!(r#"{{"path":"app/{name}","kind":"source","language":"java"}}"#))
        .collect();
    let compilations: Vec<String> = compilations
        .iter()
        .map(|(name, depends_on, args)| {
            let args = args.map_or(String::new(), |a| format!(r#","java_compiler_args":{a}"#));
            format!(
                r#"{{"name":"{name}","source_roots":["app/{name}"],"scopes":[],
                "depends_on":[{depends_on}]{args}}}"#
            )
        })
        .collect();
    write(
        root,
        ".vlie/project.json",
        &format!(
            r#"{{"version":3,"modules":[{{"id":"app","path":"app","source_roots":[{}],
            "compiler":{{"java_compiler_args":["-sourcepath","first:second"]}},
            "compilations":[{}]}}]}}"#,
            roots.join(","),
            compilations.join(",")
        ),
    );
}

struct Project {
    db: VlieDatabase,
    vfs: Vfs,
    files: Vec<(String, FileId)>,
}

impl Project {
    fn load(root: &Path) -> Self {
        let mut project = Self {
            db: VlieDatabase::new(),
            vfs: Vfs::new(),
            files: Vec::new(),
        };
        project.reload(root);
        project
    }

    /// Reads the project model again into the same database.
    fn reload(&mut self, root: &Path) {
        let report = vlie_workspace::bootstrap_workspace(&mut self.db, &mut self.vfs, root);
        self.db.set_availability(AvailabilityLevel::FullSemantic);
        self.files = report
            .files_indexed
            .iter()
            .map(|&id| (self.vfs.file_path(id).to_string_lossy().into_owned(), id))
            .collect();
    }

    /// The code and the source text of each error in the file `path` ends
    /// with.
    fn errors(&self, path: &str) -> Vec<(String, String)> {
        let id = self
            .files
            .iter()
            .find(|(name, _)| name.ends_with(path))
            .expect(SETUP)
            .1;
        let file = self.db.lookup_file(id).expect(SETUP);
        let text = file.content(&self.db);
        vlie_analysis::all_diagnostics(&self.db, file)
            .iter()
            .filter(|d| d.kind.default_severity() == vlie_diagnostics::Severity::Error)
            .map(|d| {
                let range = std::ops::Range::<usize>::from(d.range);
                (d.kind.code().to_string(), text[range].to_string())
            })
            .collect()
    }
}

fn error(code: &str, text: &str) -> (String, String) {
    (code.to_string(), text.to_string())
}

/// `Shared` lies on both entries and `Only` on the second, so a compilation's
/// `Shared` is the one its first entry holds.
fn write_shared_classes(root: &Path) {
    for entry in ["first", "second"] {
        write(
            root,
            &format!("app/{entry}/p/Shared.java"),
            &format!("package p; public class Shared {{ public static int {entry}; }}"),
        );
    }
    write(
        root,
        "app/second/p/Only.java",
        "package p; public class Only {}",
    );
}

fn write_user(root: &Path, compilation: &str) {
    write(
        root,
        &format!("app/{compilation}/q/Use{compilation}.java"),
        &format!(
            "package q; class Use{compilation} {{ p.Only only; int a = p.Shared.first; \
             int b = p.Shared.second; }}"
        ),
    );
}

#[test]
fn a_compilation_reads_the_classes_of_its_own_source_path_in_entry_order() {
    let tmp = tempfile::tempdir().expect(SETUP);
    let root = tmp.path().canonicalize().expect(SETUP);
    write_shared_classes(&root);
    let compilations = [
        ("inherited", "", None),
        ("reversed", "", Some(r#"["-sourcepath","second:first"]"#)),
        ("narrow", "", Some(r#"["-sourcepath","first"]"#)),
        ("empty", "", Some(r#"["-sourcepath",""]"#)),
        ("absent", "", Some("[]")),
        ("dependent", r#""reversed""#, Some("[]")),
    ];
    for (name, ..) in &compilations {
        write_user(&root, name);
    }
    module(&root, &compilations);
    let project = Project::load(&root);
    let errors = |name: &str| project.errors(&format!("/q/Use{name}.java"));

    assert_eq!(errors("inherited"), [error("J06006", "p.Shared.second")]);
    assert_eq!(errors("reversed"), [error("J06006", "p.Shared.first")]);
    let codes = |name: &str| -> Vec<String> { errors(name).into_iter().map(|e| e.0).collect() };
    assert_eq!(codes("narrow").len(), 2, "{:?}", errors("narrow"));
    for name in ["empty", "absent"] {
        assert_eq!(codes(name).len(), 3, "{name}: {:?}", errors(name));
    }
    // `reversed` writes the classes it reads from its source path into its
    // own output, which `dependent` compiles against.
    assert!(
        !errors("dependent")
            .iter()
            .any(|(_, text)| text.contains("Only")),
        "{:?}",
        errors("dependent")
    );
}

#[test]
fn a_descriptor_puts_only_the_compilation_whose_source_path_holds_it_in_its_module() {
    let tmp = tempfile::tempdir().expect(SETUP);
    let root = tmp.path().canonicalize().expect(SETUP);
    write(&root, "app/named/module-info.java", "module m {}");
    write(&root, "app/plain/r/R.java", "package r; class R {}");
    let compilations = [
        ("inside", "", Some(r#"["-sourcepath","named"]"#)),
        ("beside", "", Some(r#"["-sourcepath","plain"]"#)),
        ("empty", "", Some(r#"["-sourcepath",""]"#)),
        ("absent", "", Some("[]")),
    ];
    for (name, ..) in &compilations {
        write(
            &root,
            &format!("app/{name}/q/Use{name}.java"),
            &format!("package q; class Use{name} {{}}"),
        );
    }
    module(&root, &compilations);
    let project = Project::load(&root);
    let codes = |name: &str| -> Vec<String> {
        let errors = project.errors(&format!("/q/Use{name}.java"));
        errors.into_iter().map(|e| e.0).collect()
    };
    assert_eq!(codes("inside"), ["J25047"]);
    for name in ["beside", "empty", "absent"] {
        assert!(codes(name).is_empty(), "{name}: {:?}", codes(name));
    }
}

/// A compilation that stops or starts giving its own source path is read by
/// the new model, and neither the old entry nor the module's is left behind.
#[test]
fn a_changed_model_replaces_a_compilations_own_source_path() {
    let tmp = tempfile::tempdir().expect(SETUP);
    let root = tmp.path().canonicalize().expect(SETUP);
    write(&root, "app/named/module-info.java", "module m {}");
    write(&root, "app/first/r/R.java", "package r; class R {}");
    write(&root, "app/main/q/Use.java", "package q; class Use {}");
    let named = r#"["-sourcepath","named"]"#;
    module(&root, &[("main", "", Some(named))]);
    let mut project = Project::load(&root);
    let codes = |project: &Project| -> Vec<String> {
        let errors = project.errors("/q/Use.java");
        errors.into_iter().map(|e| e.0).collect()
    };
    assert_eq!(codes(&project), ["J25047"]);
    for args in [None, Some("[]")] {
        module(&root, &[("main", "", args)]);
        project.reload(&root);
        assert!(codes(&project).is_empty(), "{args:?}");
        module(&root, &[("main", "", Some(named))]);
        project.reload(&root);
        assert_eq!(codes(&project), ["J25047"], "after {args:?}");
    }
}

/// A second root whose module has the first root's ID is installed under a
/// qualified one, and each root keeps its own source paths across a rescan
/// (REQ-9907).
#[test]
fn roots_with_one_module_id_each_keep_their_own_source_paths() {
    let tmp = tempfile::tempdir().expect(SETUP);
    let base = tmp.path().canonicalize().expect(SETUP);
    let roots = [base.join("one"), base.join("two")];
    let named = r#"["-sourcepath","named"]"#;
    let mut project = Project {
        db: VlieDatabase::new(),
        vfs: Vfs::new(),
        files: Vec::new(),
    };
    let mut files = Vec::new();
    for root in &roots {
        write_shared_classes(root);
        write_user(root, "inherited");
        write(root, "app/named/module-info.java", "module m {}");
        write(root, "app/own/q/Own.java", "package q; class Own {}");
        module(root, &[("inherited", "", None), ("own", "", Some(named))]);
        project.reload(root);
        files.append(&mut project.files);
    }
    project.reload(&roots[1]);
    files.append(&mut project.files);
    project.files = files;

    for root in ["one", "two"] {
        let inherited = project.errors(&format!("{root}/app/inherited/q/Useinherited.java"));
        assert_eq!(inherited, [error("J06006", "p.Shared.second")], "{root}");
        let own = project.errors(&format!("{root}/app/own/q/Own.java"));
        let codes: Vec<String> = own.into_iter().map(|e| e.0).collect();
        assert_eq!(codes, ["J25047"], "{root}");
    }
}

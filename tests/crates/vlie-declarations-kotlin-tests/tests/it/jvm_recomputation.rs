// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which edits compute a file's JVM projection again, and which change it.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_declarations_kotlin::jvm_projection::{JvmProjection, jvm_projection};
use vlie_item_tree::item_tree::ItemTree;
use vlie_salsa::{SourceFile, TestDb};

use crate::jvm_view::{View, compile};

/// A query that reads the projection, to see whether its readers run again.
#[salsa::tracked]
fn projected_tree(db: &dyn vlie_salsa::Db, file: SourceFile) -> Arc<ItemTree> {
    jvm_projection(db, file).tree.clone()
}

type Logs = Arc<Mutex<Option<Vec<String>>>>;

struct Watched {
    logs: Logs,
    db: TestDb,
    files: Vec<SourceFile>,
}

const SUBJECT: &str = "package p\n\
     class Impl : Base() {\n\
         override fun f(x: Id) { g() }\n\
         fun g(): Int = 1\n\
         val list: List<Number> = TODO()\n\
     }\n";
const VALUE: &str = "package p\n@JvmInline value class Id(val raw: Int)";
const FAR: &str = "package other\nclass Far";
const BASE: &str = "package p\nopen class Base { protected open fun f(x: Id) { println() } }";

impl Watched {
    /// The subject, its value class, its supertype and a file of another
    /// package.
    fn new() -> Self {
        let logs: Logs = Arc::default();
        let mut db = TestDb::with_logs(Arc::clone(&logs));
        let (files, ids): (Vec<_>, Vec<_>) = [SUBJECT, VALUE, BASE, FAR]
            .iter()
            .map(|text| db.add_kotlin(text))
            .unzip();
        db.seal_workspace();
        compile(&mut db, &ids, &["-module-name=main"]);
        Self { logs, db, files }
    }

    fn projection(&self) -> JvmProjection {
        jvm_projection(self.db.db(), self.files[0]).clone()
    }

    /// How often the projection of the subject and its reader are computed
    /// when the reader is asked.
    fn computed(&self) -> [usize; 2] {
        *self.logs.lock() = Some(Vec::new());
        projected_tree(self.db.db(), self.files[0]);
        let events = self.logs.lock().take().expect("the list just set");
        ["jvm_projection(", "projected_tree("]
            .map(|query| events.iter().filter(|event| event.contains(query)).count())
    }
}

#[test]
fn a_projection_is_computed_once() {
    let watched = Watched::new();
    assert_eq!(watched.computed(), [1, 1]);
    assert_eq!(watched.computed(), [0, 0]);
}

#[test]
fn an_edit_that_changes_no_declaration_reaches_no_reader() {
    for (what, file, text) in [
        (
            "a body of the file",
            0,
            SUBJECT.replace("{ g() }", "{ g(); g() }"),
        ),
        (
            "an initializer's value",
            0,
            SUBJECT.replace("= TODO()", "= listOf(1)"),
        ),
        ("a comment of the file", 0, format!("{SUBJECT}// more\n")),
        ("a comment of the supertype", 2, format!("// new\n{BASE}")),
        (
            "a body of the supertype",
            2,
            BASE.replace("println()", "print(1)"),
        ),
        (
            "a comment of the value class",
            1,
            format!("{VALUE} // an identifier"),
        ),
        (
            "a declaration of another package",
            3,
            "package other\nclass Far { fun f() {} }".to_owned(),
        ),
    ] {
        let mut watched = Watched::new();
        assert_eq!(watched.computed(), [1, 1], "{what}");
        let before = watched.projection();
        let edited = watched.files[file];
        watched.db.set_file_text(edited, &text);
        assert_eq!(watched.computed()[1], 0, "{what}");
        assert_eq!(watched.projection(), before, "{what}");
    }
}

/// Each edit changes one fact the projection states, in this file or in one
/// it reads, and the new answer is the one a fresh database gives.
#[test]
fn an_edit_of_what_a_projection_reads_changes_it() {
    for (what, file, text) in [
        (
            "a parameter's type",
            0,
            SUBJECT.replace("g(): Int", "g(): Long"),
        ),
        (
            "a member's visibility",
            0,
            SUBJECT.replace("fun g()", "private fun g()"),
        ),
        (
            "what the value class wraps",
            1,
            VALUE.replace("raw: Int", "raw: String"),
        ),
        (
            "whether the class is a value class",
            1,
            VALUE.replace("@JvmInline value ", ""),
        ),
        (
            "the overridden visibility",
            2,
            BASE.replace("protected ", ""),
        ),
    ] {
        let mut watched = Watched::new();
        assert_eq!(watched.computed(), [1, 1], "{what}");
        let before = watched.projection();
        let edited = watched.files[file];
        watched.db.set_file_text(edited, &text);
        assert_eq!(watched.computed(), [1, 1], "{what}");
        let after = watched.projection();
        assert_ne!(after, before, "{what}");

        let mut texts = [SUBJECT, VALUE, BASE];
        texts[file] = &text;
        let fresh = View::among(&texts[1..], texts[0]);
        let lines = |tree: &ItemTree| format!("{:?}", names_of(tree));
        assert_eq!(
            lines(&after.tree),
            lines(&fresh.projection().tree),
            "{what}"
        );
    }
}

/// The name, visibility and types of each method of the first class.
fn names_of(tree: &ItemTree) -> Vec<String> {
    let vlie_item_tree::Item::Class(class) = &tree.items[0] else {
        panic!("a class comes first");
    };
    class
        .members
        .iter()
        .filter_map(|member| match member {
            vlie_item_tree::MemberItem::Method(f) => Some(format!(
                "{:?} {} {:?} {:?}",
                f.visibility,
                f.name,
                f.params.iter().map(|p| &p.type_ref).collect::<Vec<_>>(),
                f.return_type
            )),
            _ => None,
        })
        .collect()
}

/// The module's name is an input of its own.
#[test]
fn another_module_name_renames_the_internal_members() {
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin("class A { internal fun f() {} }");
    db.seal_workspace();
    let mut view = View { db, file };
    for (module, name) in [("one", "f$one"), ("two", "f$two")] {
        compile(&mut view.db, &[id], &[&format!("-module-name={module}")]);
        assert_eq!(view.members("A"), [format!("public final void {name}()")]);
    }
}

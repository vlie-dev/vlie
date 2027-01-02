// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When a file's import map and its diagnostics are used again, and when they
//! are computed again.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_core::MemoBudget;
use vlie_declaration_resolution::{file_import_map, resolution_diagnostics, set_memo_capacity};
use vlie_salsa::{SourceFile, TestDb};

use crate::import_support::{JAVA, kinds, singles, stars};

type Logs = Arc<Mutex<Option<Vec<String>>>>;

const DECLARED: &str = "package p; public class A { public static int f; void m() { int x = 1; } }";
const USER: &str = "package u; import p.A; import p.Gone; import static p.A.*; \
     class U { void m() { int x = 1; } }";

struct Watched {
    logs: Logs,
    db: TestDb,
    declared: SourceFile,
    user: SourceFile,
}

/// What one file's imports bind, bring in and report.
#[derive(Debug, PartialEq)]
struct Answer {
    singles: Vec<String>,
    stars: Vec<String>,
    reported: String,
}

fn watched() -> Watched {
    let logs: Logs = Arc::default();
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let (declared, _) = db.add_java(DECLARED);
    let (user, _) = db.add_java(USER);
    db.seal_workspace();
    Watched {
        logs,
        db,
        declared,
        user,
    }
}

impl Watched {
    fn answer(&self) -> Answer {
        let db = self.db.db();
        let map = file_import_map(db, self.user);
        let diagnostics = resolution_diagnostics(db, self.user);
        assert_eq!(*diagnostics, *map.diagnostics, "the map's own diagnostics");
        Answer {
            singles: singles(db, &map),
            stars: stars(db, &map.on_demand[..map.first_implicit]),
            reported: kinds(&diagnostics),
        }
    }

    /// The answer, with how often the map and the diagnostics were computed
    /// for it.
    fn computed(&self) -> (usize, usize, Answer) {
        *self.logs.lock() = Some(Vec::new());
        let answer = self.answer();
        let events = self.logs.lock().take().expect("the list just set");
        let ran = |query: &str| events.iter().filter(|event| event.contains(query)).count();
        (
            ran("file_import_map("),
            ran("resolution_diagnostics("),
            answer,
        )
    }
}

fn first_answer() -> Answer {
    Answer {
        singles: vec!["A -> p.A".to_owned(), "Gone -> ?".to_owned()],
        stars: vec!["static p.A".to_owned()],
        reported: "J03001".to_owned(),
    }
}

#[test]
fn a_second_read_computes_no_import_map() {
    let watched = watched();
    assert_eq!(watched.computed(), (1, 1, first_answer()));
    assert_eq!(watched.computed(), (0, 0, first_answer()));
}

/// The map reads the item tree, which a body or a comment leaves equal.
#[test]
fn an_edit_to_a_body_computes_no_import_map() {
    for (what, edit_user, text) in [
        (
            "the importing file's body",
            true,
            USER.replace("int x = 1;", "int x = 2; String s = \"\"; f();"),
        ),
        (
            "a comment after the class",
            true,
            format!("{USER} // later"),
        ),
        (
            "the body of an imported class",
            false,
            DECLARED.replace("int x = 1;", ""),
        ),
    ] {
        let mut watched = watched();
        let before = watched.answer();
        let edited = if edit_user {
            watched.user
        } else {
            watched.declared
        };
        watched.db.set_file_text(edited, &text);
        assert_eq!(watched.computed(), (0, 0, before), "{what}");
    }
}

#[test]
fn an_edit_to_an_import_computes_the_map_and_its_diagnostics_again() {
    for (what, text, bound, reported) in [
        (
            "an import that now resolves",
            USER.replace("p.Gone", "p.A"),
            vec!["A -> p.A, p.A"],
            "",
        ),
        (
            "a removed import",
            USER.replace("import p.A;", ""),
            vec!["Gone -> ?"],
            "J03001",
        ),
        (
            "a new import",
            USER.replace("import p.A;", "import p.A; import p.Lost;"),
            vec!["A -> p.A", "Gone -> ?", "Lost -> ?"],
            "J03001 J03001",
        ),
    ] {
        let mut watched = watched();
        assert_eq!(watched.answer(), first_answer(), "{what}: before");
        watched.db.set_file_text(watched.user, &text);
        let (maps, diagnostics, answer) = watched.computed();
        assert_eq!((maps, diagnostics), (1, 1), "{what}");
        assert_eq!(answer.singles, bound, "{what}");
        assert_eq!(answer.reported, reported, "{what}");
    }
}

/// A new map whose diagnostics are the same one's value is still another map,
/// and a map that comes out equal leaves its diagnostics alone.
#[test]
fn a_map_that_comes_out_equal_leaves_the_diagnostics_uncomputed() {
    let mut watched = watched();
    assert_eq!(watched.answer(), first_answer());
    watched
        .db
        .set_file_text(watched.user, &format!("{USER} class Another {{}}"));
    assert_eq!(watched.computed(), (1, 0, first_answer()));
}

/// The map follows the declarations it read in other files.
#[test]
fn a_declaration_that_an_import_names_changes_the_map() {
    for (what, text, bound, reported) in [
        (
            "the class is renamed to the missing one",
            DECLARED.replace("class A", "class Gone"),
            vec!["A -> ?", "Gone -> p.Gone"],
            "J03001",
        ),
        (
            "the class is hidden",
            DECLARED.replace("public class", "class"),
            vec!["A -> p.A", "Gone -> ?"],
            "J04006 J03001 J04006",
        ),
    ] {
        let mut watched = watched();
        assert_eq!(watched.answer(), first_answer(), "{what}: before");
        watched.db.set_file_text(watched.declared, &text);
        let answer = watched.answer();
        assert_eq!(answer.singles, bound, "{what}");
        assert_eq!(answer.stars, Vec::<String>::new(), "{what}");
        assert_eq!(answer.reported, reported, "{what}");
    }
}

#[test]
fn an_evicted_map_computes_to_an_equal_answer() {
    let mut watched = watched();
    let before = watched.answer();
    let map = file_import_map(watched.db.db(), watched.user);
    let written = (map.resolved_java_singles.clone(), map.diagnostics.clone());
    drop(map);
    set_memo_capacity(watched.db.db_mut(), MemoBudget::Flush);
    // Reading the other file's map makes this one's the older entry, and
    // Salsa drops what is over its capacity when a revision begins.
    file_import_map(watched.db.db(), watched.declared);
    resolution_diagnostics(watched.db.db(), watched.declared);
    watched
        .db
        .set_file_text(watched.declared, &format!("{DECLARED} // later"));
    assert_eq!(watched.computed(), (1, 1, before));
    let map = file_import_map(watched.db.db(), watched.user);
    assert_eq!(
        (map.resolved_java_singles.clone(), map.diagnostics.clone()),
        written
    );
}

/// With room for every file, the same steps compute nothing again.
#[test]
fn a_map_within_the_capacity_is_not_computed_again() {
    let mut watched = watched();
    let before = watched.answer();
    file_import_map(watched.db.db(), watched.declared);
    resolution_diagnostics(watched.db.db(), watched.declared);
    watched
        .db
        .set_file_text(watched.declared, &format!("{DECLARED} // later"));
    assert_eq!(watched.computed(), (0, 0, before));
}

/// Every way a Java import reaches a declaration of [`JAVA`], a file each.
const IMPORTS: &[&str] = &[
    "import p.Open;",
    "import p.Open.Pub;",
    "import p.Sub.Pub;",
    "import q.Far.Pub.Deep;",
    "import p.Hidden.In;",
    "import p.Amb.T;",
    "import p.*;",
    "import p.Open.*;",
    "import p.Sub.Pub.*;",
    "import p.Hidden.*;",
    "import static p.Open.field;",
    "import static p.Sub.over;",
    "import static p.Amb.C;",
    "import static p.Sub.*;",
    "import static p.Hidden.H;",
];

/// A workspace of `sources` and of a file for each of [`IMPORTS`], with the
/// files of both.
fn importers(sources: &[String]) -> (TestDb, Vec<SourceFile>, Vec<SourceFile>) {
    let mut db = TestDb::new();
    let declared = sources.iter().map(|source| db.add_java(source).0).collect();
    let users = IMPORTS
        .iter()
        .enumerate()
        .map(|(at, import)| db.add_java(&format!("package u{at}; {import}")).0)
        .collect();
    db.seal_workspace();
    (db, declared, users)
}

/// A map that misses a dependency keeps its old answer, which a database that
/// never saw the old declarations can't have.
#[test]
fn each_changed_declaration_leads_to_the_answer_of_a_new_database() {
    let original: Vec<String> = JAVA.iter().map(|source| (*source).to_owned()).collect();
    let all = |db: &TestDb, users: &[SourceFile]| -> Vec<(Vec<String>, Vec<String>, String)> {
        users
            .iter()
            .map(|&user| {
                let map = file_import_map(db.db(), user);
                (
                    singles(db.db(), &map),
                    stars(db.db(), &map.on_demand),
                    kinds(&map.diagnostics),
                )
            })
            .collect()
    };
    for (from, to) in [
        ("public class Open {", "class Open {"),
        ("public class Open {", "public class Other {"),
        (
            "public static class Pub { public",
            "static class Pub { public",
        ),
        (
            "public static class Deep {}",
            "private static class Deep {}",
        ),
        ("class Hidden { public", "public class Hidden { public"),
        ("extends Open implements Marks", "implements Marks"),
        ("extends p.Open", "extends q.Open"),
        ("implements Left, Right", "implements Left"),
        (
            "package p; public interface Right",
            "package gone; public interface Right",
        ),
        (
            "public static int field; public int instance;",
            "public int field;",
        ),
        (
            "public static void over(int a) {} public static int field;",
            "",
        ),
    ] {
        let at = original
            .iter()
            .position(|source| source.contains(from))
            .unwrap_or_else(|| panic!("no declaration has {from}"));
        let mut changed = original.clone();
        changed[at] = changed[at].replacen(from, to, 1);

        let (mut db, declared, users) = importers(&original);
        let before = all(&db, &users);
        db.set_file_text(declared[at], &changed[at]);
        let after = all(&db, &users);
        let (fresh, _, fresh_users) = importers(&changed);
        assert_eq!(after, all(&fresh, &fresh_users), "{from} -> {to}");
        assert_ne!(after, before, "{from} -> {to} changes some import");

        db.set_file_text(declared[at], &original[at]);
        assert_eq!(all(&db, &users), before, "{to} -> {from}");
    }
}

// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which texts of a KDoc comment are links, and what each link names from
//! the declaration its comment documents.

use vlie_analysis_documentation::documentation::{DocTarget, references, resolve_reference};
use vlie_core::Language;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_salsa::{SourceFile, TestDb};

use crate::support::comment_with;

/// The links of the comment `comment` of a Kotlin file.
fn links(comment: &str) -> Vec<String> {
    let source = format!("{comment}\nfun f() {{}}");
    let (db, file) = TestDb::single_kotlin(&source);
    references(&comment_with(&db, file, "/"), Language::Kotlin)
        .into_iter()
        .map(|range| source[range].to_owned())
        .collect()
}

#[test]
fn a_bracketed_name_is_a_link() {
    for (text, expected) in [
        ("[a]", &["a"] as &[&str]),
        ("[a.B.c]", &["a.B.c"]),
        ("[A#b]", &["A#b"]),
        ("[#b]", &["#b"]),
        ("[f()] [f(Int, a.B)]", &["f()", "f(Int, a.B)"]),
        ("[the b][B]", &["B"]),
        ("[a][b][c]", &["c"]),
        ("[[a]]", &["a"]),
        ("[`is it`] [`when`.x]", &["`is it`", "`when`.x"]),
        ("[größe_1$]", &["größe_1$"]),
        ("[a] (b)", &["a"]),
        // The text of a web link, and what spells no name.
        ("[a](https://x)", &[]),
        ("[]", &[]),
        ("[a b]", &[]),
        ("[a-b]", &[]),
        ("[a..b]", &[]),
        ("[.a]", &[]),
        ("[a.]", &[]),
        ("[a#]", &[]),
        ("[a#b#c]", &[]),
        ("[a#b.c]", &[]),
        ("[``]", &[]),
        ("[`a]", &[]),
        ("[`a\nb`]", &[]),
        ("[f(]", &[]),
        ("[f(a)b]", &[]),
        ("[f((a))]", &[]),
        ("[f(a,\nb)]", &[]),
        ("[a", &[]),
        ("a]", &[]),
    ] {
        assert_eq!(links(&format!("/** {text} */")), expected, "text: {text}");
    }
}

#[test]
fn a_link_range_counts_bytes_from_the_start_of_the_file() {
    let source = "// ü\n/** 😀 [größe] 漢 [b] */\nfun f() {}";
    let (db, file) = TestDb::single_kotlin(source);
    let found: Vec<(usize, usize)> = references(&comment_with(&db, file, "/**"), Language::Kotlin)
        .into_iter()
        .map(|r| (usize::from(r.start()), usize::from(r.end())))
        .collect();
    let at = |text: &str| {
        let start = source.find(text).unwrap();
        (start, start + text.len())
    };
    let b = source.find("[b]").unwrap() + 1;
    assert_eq!(found, [at("größe"), (b, b + 1)]);
}

#[test]
fn only_a_doc_comment_holds_links() {
    for comment in ["/* [a] */", "// [a]", "/// [a]"] {
        assert!(links(comment).is_empty(), "comment: {comment}");
    }
}

/// Where `target` leads, in words.
fn describe(db: &TestDb, target: Option<DocTarget<'_>>) -> String {
    let db = db.db();
    let member = |kind: &str, id: MemberId<'_>| {
        let member = vlie_declaration_index::type_decl(db, id.owner)
            .member(db, id.index)
            .expect("the member exists");
        let owner = id.owner.fqn(db).class_path.join(".");
        format!("{kind} {owner}.{}", member.name)
    };
    match target {
        None => "nothing".to_owned(),
        Some(DocTarget::Symbol(DefKind::Type(class))) => {
            let fqn = class.fqn(db);
            format!("type {}.{}", fqn.package, fqn.class_path.join("."))
        }
        Some(DocTarget::Symbol(DefKind::Function(id))) => member("function", id),
        Some(DocTarget::Symbol(DefKind::Property(id))) => member("property", id),
        Some(DocTarget::Symbol(DefKind::Field(id))) => member("field", id),
        Some(DocTarget::Symbol(DefKind::Constructor(id))) => member("constructor", id),
        Some(DocTarget::Symbol(_)) => "another symbol".to_owned(),
        Some(DocTarget::Local(target)) => {
            let file = vlie_salsa::Db::lookup_file(db, target.file).unwrap();
            let text = file.content(db);
            format!(
                "{} in {}",
                &text[target.focus_range], &text[target.full_range]
            )
        }
    }
}

/// Checks what each link of the comment of `file` that holds `marker` names.
#[track_caller]
fn assert_links(db: &TestDb, file: SourceFile, marker: &str, expected: &[(&str, &str)]) {
    let comment = comment_with(db, file, marker);
    let text = file.content(db.db());
    let found: Vec<(&str, String)> = references(&comment, Language::Kotlin)
        .into_iter()
        .map(|range| {
            let link = &text[range];
            let target = resolve_reference(db.db(), file, &comment, link);
            (link, describe(db, target))
        })
        .collect();
    let found: Vec<(&str, &str)> = found.iter().map(|(l, t)| (*l, t.as_str())).collect();
    assert_eq!(found, expected, "in {text}");
}

/// A workspace of Kotlin files, the last one returned.
fn kotlin(files: &[&str]) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let mut last = None;
    for text in files {
        last = Some(db.add_kotlin(text).0);
    }
    db.seal_workspace();
    (db, last.expect("a file"))
}

#[test]
fn a_member_is_read_from_the_types_around_the_comment_outwards() {
    let (db, file) = kotlin(&["package p
interface Top { fun top() }
open class Base : Top { fun low() {}; val size = 1; override fun top() {} }
class Outer(val own: Int) {
    fun outer() {}
    fun low() {}
    /** marker [low] [size] [top] [outer] [own] [Inner] [missing] [Outer.low] [Base.low]
     * [Inner.size] [Inner#outer] [#low] [Base#size] [Outer.Inner.low] [p.Outer] [p.Outer.low] */
    inner class Inner : Base() { }
}"]);
    assert_links(
        &db,
        file,
        "marker",
        &[
            ("low", "function Base.low"),
            ("size", "property Base.size"),
            ("top", "function Base.top"),
            ("outer", "function Outer.outer"),
            ("own", "property Outer.own"),
            ("Inner", "type p.Outer.Inner"),
            ("missing", "nothing"),
            ("Outer.low", "function Outer.low"),
            ("Base.low", "function Base.low"),
            ("Inner.size", "property Base.size"),
            ("Inner#outer", "nothing"),
            ("#low", "function Base.low"),
            ("Base#size", "property Base.size"),
            ("Outer.Inner.low", "function Base.low"),
            ("p.Outer", "type p.Outer"),
            ("p.Outer.low", "function Outer.low"),
        ],
    );
}

/// An object, a companion and an enum class are types around a comment as any
/// class is, and a member of one needs its name from outside.
#[test]
fn an_object_and_an_enum_class_give_their_members() {
    let (db, file) = kotlin(&["package p
class K {
    fun out() {}
    object O {
        fun inner() {}
        /** marker1 [inner] [out] [O.inner] [K.O.inner] [O] [O.out] */
        val x = 1
    }
    companion object {
        fun shared() {}
        /** marker2 [shared] [out] [inner] [Companion.shared] */
        val y = 1
    }
    /** marker3 [inner] [O.inner] [Companion.shared] [K.Companion] [K.Companion.shared] */
    fun z() {}
}
enum class Color(val code: Int) {
    RED(1);
    /** marker4 [RED] [Color.RED] [code] [Color.code] [Color.GREEN] */
    fun mix() {}
}"]);
    assert_links(
        &db,
        file,
        "marker1",
        &[
            ("inner", "function K.O.inner"),
            ("out", "function K.out"),
            ("O.inner", "function K.O.inner"),
            ("K.O.inner", "function K.O.inner"),
            ("O", "type p.K.O"),
            ("O.out", "nothing"),
        ],
    );
    assert_links(
        &db,
        file,
        "marker2",
        &[
            ("shared", "function K.Companion.shared"),
            ("out", "function K.out"),
            ("inner", "nothing"),
            ("Companion.shared", "function K.Companion.shared"),
        ],
    );
    assert_links(
        &db,
        file,
        "marker3",
        &[
            ("inner", "nothing"),
            ("O.inner", "function K.O.inner"),
            ("Companion.shared", "function K.Companion.shared"),
            ("K.Companion", "type p.K.Companion"),
            ("K.Companion.shared", "function K.Companion.shared"),
        ],
    );
    assert_links(
        &db,
        file,
        "marker4",
        &[
            ("RED", "field Color.RED"),
            ("Color.RED", "field Color.RED"),
            ("code", "property Color.code"),
            ("Color.code", "property Color.code"),
            ("Color.GREEN", "nothing"),
        ],
    );
}

#[test]
fn a_type_named_as_its_own_member_is_its_constructor() {
    let (db, file) = kotlin(&["package p
class A(x: Int) {
    /** marker [A.A] [A] [A(Int)] [A()] [B.B] [D.D] [#A] */
    fun f() {}
}
interface B
class D"]);
    assert_links(
        &db,
        file,
        "marker",
        &[
            ("A.A", "constructor A.<init>"),
            ("A", "type p.A"),
            ("A(Int)", "constructor A.<init>"),
            ("A()", "nothing"),
            ("B.B", "nothing"),
            // No declaration stands for the default constructor.
            ("D.D", "nothing"),
            ("#A", "constructor A.<init>"),
        ],
    );
}

/// A name alone is the documented declaration's own parameter first.
#[test]
fn a_parameter_of_the_documented_declaration_comes_first() {
    let (db, file) = kotlin(&["package p
class count
/** marker1 [count] [other] [other()] [#other] [`in`] [nested] [local] [x] */
fun f(count: Int, other: String = run { val local = 1; fun g(nested: Int) {}; \"\" }, `in`: Int,
    call: (x: Int) -> Unit) { fun inner(local: Int) {} }
fun other() {}
/** marker2 [size] [plain] [deep] */
class C(val size: Int, plain: String) {
    fun m(deep: Int) {}
    /** marker3 [size] [plain] [third] */
    constructor(third: Int) : this(third, \"\")
    /** marker4 [size] [plain] */
    fun n() {}
}"]);
    assert_links(
        &db,
        file,
        "marker1",
        &[
            ("count", "count in count: Int"),
            (
                "other",
                "other in other: String = run { val local = 1; fun g(nested: Int) {}; \"\" }",
            ),
            ("other()", "function File0Kt.other"),
            ("#other", "function File0Kt.other"),
            ("`in`", "`in` in `in`: Int"),
            ("nested", "nothing"),
            ("local", "nothing"),
            ("x", "nothing"),
        ],
    );
    assert_links(
        &db,
        file,
        "marker2",
        &[
            ("size", "size in val size: Int"),
            ("plain", "plain in plain: String"),
            ("deep", "nothing"),
        ],
    );
    assert_links(
        &db,
        file,
        "marker3",
        &[
            ("size", "property C.size"),
            ("plain", "nothing"),
            ("third", "third in third: Int"),
        ],
    );
    assert_links(
        &db,
        file,
        "marker4",
        &[("size", "property C.size"), ("plain", "nothing")],
    );
}

const LIBRARY: &str = "package lib
fun helper() {}
val shared = 1
fun both() {}
class Tool { fun use() {} }";
const SECOND: &str = "package second\nfun both() {}\nfun starred() {}";

#[test]
fn a_top_level_name_is_read_from_the_imports_and_the_package() {
    let (db, file) = kotlin(&[
        LIBRARY,
        SECOND,
        "package app
import lib.helper as h
import lib.shared
import lib.Tool as T
import second.*
import Unpackaged
/** marker [h] [helper] [shared] [starred] [own] [lib.helper] [second.both] [both] [T] [T.use]
 * [Tool] [lib.Tool.use] [app.own] [lib.gone] [gone.helper] [lib] */
fun own() {}",
    ]);
    assert_links(
        &db,
        file,
        "marker",
        &[
            ("h", "function File0Kt.helper"),
            // The alias takes the place of the name it renames.
            ("helper", "nothing"),
            ("shared", "property File0Kt.shared"),
            ("starred", "function File1Kt.starred"),
            ("own", "function File2Kt.own"),
            ("lib.helper", "function File0Kt.helper"),
            ("second.both", "function File1Kt.both"),
            ("both", "function File1Kt.both"),
            ("T", "type lib.Tool"),
            ("T.use", "function Tool.use"),
            ("Tool", "nothing"),
            ("lib.Tool.use", "function Tool.use"),
            ("app.own", "function File2Kt.own"),
            ("lib.gone", "nothing"),
            ("gone.helper", "nothing"),
            ("lib", "nothing"),
        ],
    );
}

/// A name an import spells out comes before the file's own package, and
/// that one before a package imported whole (Kotlin specification, linked
/// scopes of a source file).
#[test]
fn an_explicit_import_hides_the_package_and_the_package_a_star_import() {
    let star = "package app\nimport lib.*\n/** marker [both] */\nfun both() {}";
    let (db, file) = kotlin(&[LIBRARY, star]);
    assert_links(&db, file, "marker", &[("both", "function File1Kt.both")]);
    let explicit = "package app\nimport second.*\nimport lib.both\n\
                    /** marker [both] */\nfun both() {}";
    let (db, file) = kotlin(&[LIBRARY, SECOND, explicit]);
    assert_links(&db, file, "marker", &[("both", "function File0Kt.both")]);
}

/// A caller may hand over a text that is no link.
#[test]
fn a_text_that_is_no_link_names_nothing() {
    let (db, file) = kotlin(&["/** marker */\nfun f() {}"]);
    let comment = comment_with(&db, file, "marker");
    for text in ["", "#", "f(", "f g", "a..f", "`f"] {
        let target = resolve_reference(db.db(), file, &comment, text);
        assert!(target.is_none(), "text: {text:?}");
    }
}

/// A comment at the end of a file documents nothing and is read in the
/// scope of the file.
#[test]
fn a_comment_that_documents_nothing_still_reads_the_file() {
    let (db, file) = kotlin(&["package p
fun f() {}
class C(val x: Int)
/** marker [f] [C] [C.C] [x] */"]);
    assert_links(
        &db,
        file,
        "marker",
        &[
            ("f", "function File0Kt.f"),
            ("C", "type p.C"),
            ("C.C", "constructor C.<init>"),
            ("x", "nothing"),
        ],
    );
}

#[test]
fn a_script_reads_its_links_as_a_kotlin_file_does() {
    let mut db = TestDb::new();
    db.add_kotlin(LIBRARY);
    let source = "import lib.helper\n/** marker [helper] [x] [lib.Tool] */\nfun f(x: Int) {}";
    let (file, _) = db.add_file_at("build.main.kts", source, Language::KotlinScript);
    db.seal_workspace();
    assert_links(
        &db,
        file,
        "marker",
        &[
            ("helper", "function File0Kt.helper"),
            ("x", "x in x: Int"),
            ("lib.Tool", "type lib.Tool"),
        ],
    );
}

#[test]
fn a_link_of_a_kotlin_file_names_a_java_class_and_its_members() {
    let mut db = TestDb::new();
    db.add_java(
        "package j; public class J { public int count; public void run() {} public J() {} }",
    );
    let (file, _) = db.add_kotlin(
        "import j.J\n/** marker [J] [J.count] [J.run] [J.J] [j.J.run] */\nclass K : J()",
    );
    db.seal_workspace();
    assert_links(
        &db,
        file,
        "marker",
        &[
            ("J", "type j.J"),
            ("J.count", "field J.count"),
            ("J.run", "function J.run"),
            ("J.J", "constructor J.<init>"),
            ("j.J.run", "function J.run"),
        ],
    );
}

// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declarations the import tests import from, and how those tests write
//! what an import map holds.

use vlie_declaration_resolution::{
    FileImportMap, ImportTarget, StarImport, StarImportSource, file_import_map,
};
use vlie_declaration_types::MemberDeclKind;
use vlie_diagnostics::Diagnostic;
use vlie_item_tree::Name;
use vlie_salsa::{Db, FileId, SourceFile, TestDb, TypeId};

/// Java declarations of each visibility, kind and way to inherit a member.
pub const JAVA: &[&str] = &[
    "package p; public class Open { \
     public static class Pub { \
         public static class Deep {} private static class DeepPriv {} public static int D; } \
     static class Pkg { public static class In {} public static int I; } \
     protected static class Prot { public static class In {} } \
     private static class Priv { public static class In {} } \
     public class Inner {} \
     public interface Face { int CONST = 1; } \
     public static int field; public int instance; \
     static int pkgField; protected static int protField; private static int privField; \
     public static void over(int a) {} public static void over(String a) {} \
     static void over(long a) {} public void over() {} \
     public static class Both {} public static int Both; public static void Both() {} }",
    "package p; class Hidden { public static class In {} public static int H; }",
    "package p; public class Sub extends Open implements Marks { \
     public static class Own {} public static void over(int a) {} public static int field; }",
    "package p; public interface Marks { int MARK = 1; static void still() {} class Tag {} }",
    "package p; public enum Color { RED, GREEN; public static Color pick() { return RED; } }",
    "package p; public @interface Note { int LEVEL = 1; }",
    "package p; public record Rec(int a) { public static int MAX = 1; }",
    "package p; public interface Left { class T {} int C = 1; static void m(int a) {} }",
    "package p; public interface Right { class T {} int C = 2; }",
    "package p; public class Amb implements Left, Right {}",
    "package p; public class Mine extends Amb { public static class T {} }",
    "package p.deep; public class Under {}",
    "package q; public class Open { public static class Pub {} public static class Pkg {} }",
    "package q; public class Far extends p.Open {}",
    "package v; public class Pkg {}",
    "package v; public class Pub {}",
    "package v; public class In {}",
    "package v; public class Hidden {}",
    "package v; public class T {}",
    "public class Root { public static class In {} public static int R; }",
];

/// A workspace of the Java files `sources` and then `user`, which is returned.
pub fn java(sources: &[&str], user: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for source in sources {
        db.add_java(source);
    }
    let (file, _) = db.add_java(user);
    db.seal_workspace();
    (db, file)
}

/// `target` as the file `from` sees it: `p.Open` for a class, `p.Open#f` for
/// a field or property, `p.Open#f(2)` for a method of two parameters, `p.#f`
/// for a top-level one of Kotlin, `alias` for a typealias and `?` for an
/// unresolved import.
pub fn target<'db>(db: &'db dyn Db, from: FileId, target: &ImportTarget<'db>) -> String {
    match target {
        ImportTarget::Type(class) => class.fqn(db).display(),
        ImportTarget::Member {
            owner,
            member_index,
        } => member(db, from, *owner, *member_index),
        ImportTarget::TypeAlias(_) => "alias".to_owned(),
        ImportTarget::Unresolved => "?".to_owned(),
    }
}

/// The member at `index` of `owner`, written as [`target`] does.
pub fn member<'db>(db: &'db dyn Db, from: FileId, owner: TypeId<'db>, index: u32) -> String {
    let decl = vlie_declaration_index::type_decl_from(db, from, owner);
    let member = decl
        .member(db, index)
        .unwrap_or_else(|| panic!("{} has no member {index}", owner.fqn(db).display()));
    let arity = match &member.kind {
        MemberDeclKind::Method { params, .. } => format!("({})", params.len()),
        _ => String::new(),
    };
    let fqn = owner.fqn(db);
    // A Kotlin file's facade has no name that Kotlin source can write.
    let class = match fqn.class_path.last() {
        Some(facade) if facade.ends_with("Kt") && fqn.package.is_empty() => String::new(),
        Some(facade) if facade.ends_with("Kt") => format!("{}.", fqn.package),
        _ => fqn.display(),
    };
    format!("{class}#{}{arity}", member.name.as_str())
}

/// The single imports of `map`, sorted: `name -> target, target`.
pub fn singles<'db>(db: &'db dyn Db, map: &FileImportMap<'db>) -> Vec<String> {
    let mut lines: Vec<String> = map
        .explicit
        .iter()
        .map(|(name, targets)| {
            let targets: Vec<String> = targets
                .iter()
                .map(|found| target(db, map.file, found))
                .collect();
            format!("{name} -> {}", targets.join(", "))
        })
        .collect();
    lines.sort();
    lines
}

/// The on-demand imports `stars`: `package p`, `type p.Open`, `static p.Open`,
/// and `alias p.Open` for one through a typealias of the class.
pub fn stars<'db>(db: &'db dyn Db, stars: &[StarImport<'db>]) -> Vec<String> {
    stars
        .iter()
        .map(|star| match &star.source {
            StarImportSource::Package(package) => {
                let names: Vec<&str> = package.segments().iter().map(Name::as_str).collect();
                format!("package {}", names.join("."))
            }
            StarImportSource::Type(class) => format!("type {}", class.fqn(db).display()),
            StarImportSource::Alias(class) => format!("alias {}", class.fqn(db).display()),
            StarImportSource::Static(class) => format!("static {}", class.fqn(db).display()),
        })
        .collect()
}

/// `diagnostics` of the one-line file `text` as `J03001@12 p.Gone`: the code,
/// the column the compiler reports at, counted from 1, and the arguments. A
/// range still starts with the space before an import, which the analysis
/// trims.
pub fn reports(text: &str, diagnostics: &[Diagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .map(|found| {
            let start = usize::from(found.reported_at());
            let written = &text[start..];
            let column = start + written.len() - written.trim_start().len() + 1;
            let mut line = format!("{}@{column}", found.code());
            for arg in &found.args {
                line.push(' ');
                line.push_str(arg);
            }
            line
        })
        .collect()
}

/// A Java file of one line, what its single imports bind and what they report.
pub type JavaCase<'a> = (&'a str, &'a [&'a str], &'a [&'a str]);

/// Check `cases`, each in a workspace of its own beside [`JAVA`].
pub fn check_java(cases: &[JavaCase<'_>]) {
    let mut wrong = Vec::new();
    for &(user, bound, reported) in cases {
        let (db, file) = java(JAVA, user);
        let map = file_import_map(db.db(), file);
        let found = (singles(db.db(), &map), reports(user, &map.diagnostics));
        if found.0 != bound || found.1 != reported {
            wrong.push(format!(
                "{user}\n  expected {bound:?} {reported:?}\n  found    {:?} {:?}",
                found.0, found.1
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The codes of `diagnostics`, joined by spaces.
pub fn kinds(diagnostics: &[Diagnostic]) -> String {
    let codes: Vec<&str> = diagnostics.iter().map(Diagnostic::code).collect();
    codes.join(" ")
}

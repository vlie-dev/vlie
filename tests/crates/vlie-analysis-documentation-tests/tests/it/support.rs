// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace of source files, and what the references in them name.

use std::io::{Cursor, Write as _};
use std::sync::Arc;

use vlie_analysis_documentation::documentation::java::{JavaDocTarget, doc_reference_targets};
use vlie_analysis_documentation::documentation::{DocTarget, java_target};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_core::Language;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::is_local_or_anonymous;
use vlie_parse_queries::SyntaxToken;
use vlie_salsa::{ClasspathInput, JarEntry, SourceFile, TestDb, TypeId};
use vlie_test_mocks::MemoryArchiveSource;

/// The classes of the JDK the tests name, each with the members they use.
const JDK: &[(&str, &str)] = &[
    (
        "java/lang/Object.java",
        "package java.lang; public class Object { public Object() {} \
         public boolean equals(Object o) { return true; } public int hashCode() { return 0; } \
         public void wait(long millis) {} }",
    ),
    (
        "java/lang/String.java",
        "package java.lang; public final class String implements CharSequence, \
         java.io.Serializable, Comparable<String> { public int length() { return 0; } }",
    ),
    (
        "java/lang/CharSequence.java",
        "package java.lang; public interface CharSequence { int length(); }",
    ),
    (
        "java/lang/Comparable.java",
        "package java.lang; public interface Comparable<T> { int compareTo(T other); }",
    ),
    (
        "java/lang/Runnable.java",
        "package java.lang; public interface Runnable { void run(); }",
    ),
    (
        "java/lang/Cloneable.java",
        "package java.lang; public interface Cloneable {}",
    ),
    (
        "java/lang/Enum.java",
        "package java.lang; public abstract class Enum<E extends Enum<E>> \
         { public final int ordinal() { return 0; } }",
    ),
    (
        "java/lang/Number.java",
        "package java.lang; public abstract class Number implements java.io.Serializable \
         { public abstract int intValue(); }",
    ),
    (
        "java/lang/Record.java",
        "package java.lang; public abstract class Record \
         { public abstract int hashCode(); }",
    ),
    (
        "java/lang/Integer.java",
        "package java.lang; public final class Integer extends Number \
         implements Comparable<Integer> { public int intValue() { return 0; } }",
    ),
    (
        "java/lang/annotation/Annotation.java",
        "package java.lang.annotation; public interface Annotation \
         { Class<? extends Annotation> annotationType(); }",
    ),
    (
        "java/io/Serializable.java",
        "package java.io; public interface Serializable {}",
    ),
    (
        "java/util/List.java",
        "package java.util; public interface List<E> { boolean add(E e); }",
    ),
    (
        "java/util/ArrayList.java",
        "package java.util; public class ArrayList<E> implements List<E> \
         { public ArrayList(int size) {} public boolean add(E e) { return true; } }",
    ),
];

/// A Java file at `path` in a workspace that holds [`JDK`] and `others`,
/// Java files and, where a path ends in `.kt`, Kotlin ones.
pub fn workspace(path: &str, source: &str, others: &[(&str, &str)]) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for (path, text) in JDK.iter().chain(others) {
        let language = if path.ends_with(".kt") {
            Language::Kotlin
        } else {
            Language::Java
        };
        db.add_file_at(path, text, language);
    }
    let (file, _) = db.add_file_at(path, source, Language::Java);
    db.seal_workspace();
    (db, file)
}

/// The type `class` by its name in its package.
fn class_name(db: &TestDb, class: TypeId<'_>) -> String {
    let name = class.fqn(db.db()).class_path.join(".");
    if name.is_empty() {
        "<anonymous>".to_owned()
    } else {
        name
    }
}

/// What `target` is, in the words the tests use.
fn describe(db: &TestDb, file: SourceFile, target: &JavaDocTarget<'_>) -> String {
    match target {
        JavaDocTarget::Type(class) => format!("type {}", class_name(db, *class)),
        JavaDocTarget::TypeVariable { name, bound } => match bound {
            Some(bound) => format!("variable {name} of {}", class_name(db, *bound)),
            None => format!("variable {name} of ?"),
        },
        JavaDocTarget::Primitive => "primitive".to_owned(),
        JavaDocTarget::Package => "package".to_owned(),
        JavaDocTarget::Module => "module".to_owned(),
        JavaDocTarget::Member { owner, .. } if is_local_or_anonymous(db.db(), *owner) => {
            let text = file.content(db.db());
            let Some(DocTarget::Local(place)) = java_target(db.db(), file, target) else {
                panic!("a member of a body's class has a place")
            };
            let at = place.focus_range;
            let line = text[..usize::from(at.start())].matches('\n').count() + 1;
            format!("local {} at line {line}", &text[at])
        }
        JavaDocTarget::Member {
            owner,
            index,
            field,
        } => {
            let decl = SemanticContext::new(db.db(), file).type_decl(*owner);
            let member = decl.member(db.db(), *index).expect("the member exists");
            let owner = class_name(db, *owner);
            let name = &member.name;
            let takes = match &member.kind {
                MemberDeclKind::Method { params, .. }
                | MemberDeclKind::Constructor { params, .. } => {
                    let params: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
                    format!("({})", params.join(","))
                }
                _ => String::new(),
            };
            let kind = if *field { "field" } else { "method" };
            format!("{kind} {owner}.{name}{takes}")
        }
        JavaDocTarget::Unresolved => "unresolved".to_owned(),
        JavaDocTarget::NotInScope => "not in scope".to_owned(),
        JavaDocTarget::MissingModule(name) => format!("missing module {name}"),
        JavaDocTarget::Unknown => "unknown".to_owned(),
    }
}

/// Every reference of `file` with what it names, in source order. A
/// reference is given as its text, as its range cuts it out of the file.
pub fn named(db: &TestDb, file: SourceFile) -> Vec<(String, String)> {
    let content = file.content(db.db()).clone();
    let targets = doc_reference_targets(db.db(), file);
    let mut found: Vec<_> = targets.iter().collect();
    found.sort_by_key(|r| r.range.start());
    found
        .into_iter()
        .map(|r| (content[r.range].to_owned(), describe(db, file, &r.target)))
        .collect()
}

/// Checks that each reference in the comments of `A.java`, whose text is
/// `source`, names what `expected` lists for it, in source order.
#[track_caller]
pub fn assert_named(source: &str, expected: &[(&str, &str)]) {
    let (db, file) = workspace("A.java", source, &[]);
    assert_in(&db, file, expected);
}

/// [`assert_named`] for a file of a workspace built by the test.
#[track_caller]
pub fn assert_in(db: &TestDb, file: SourceFile, expected: &[(&str, &str)]) {
    let found = named(db, file);
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|(text, target)| (text.as_str(), target.as_str()))
        .collect();
    assert_eq!(found, expected, "in {}", file.content(db.db()));
}

/// The comment of `file` that holds `marker`.
pub fn comment_with(db: &TestDb, file: SourceFile, marker: &str) -> SyntaxToken {
    vlie_parse_queries::queries::full_cst(db.db(), file)
        .cst()
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.kind().is_trivia() && t.text().contains(marker))
        .expect("a comment with the marker")
}

/// The modules of a JDK, each with what it requires and exports, in an
/// archive laid out as `lib/ct.sym` is.
pub struct Jdk {
    archives: MemoryArchiveSource,
    entry: JarEntry,
}

impl Jdk {
    pub fn new(modules: &[(&str, &[&str], &[&str])]) -> Self {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, requires, exports) in modules {
            zip.start_file(format!("P/{name}/module-info.sig"), options)
                .unwrap();
            zip.write_all(&module_info(name, requires, exports))
                .unwrap();
            // A package is one of the module's by a class the archive holds.
            for package in *exports {
                let package = package.replace('.', "/");
                zip.start_file(format!("P/{name}/{package}/Placeholder.sig"), options)
                    .unwrap();
            }
        }
        let bytes = zip.finish().unwrap().into_inner();
        let mut archives = MemoryArchiveSource::new();
        let entry = JarEntry {
            release: Some(25),
            ..archives.zip("mock/ct.sym", bytes)
        };
        Self { archives, entry }
    }

    /// Makes it the JDK `db` reads its modules from.
    pub fn install(&self, db: &mut TestDb) {
        self.archives.install(db.db_mut());
        let classpath = ClasspathInput::new(db.db(), Arc::from([self.entry.clone()]));
        db.db_mut().set_classpath(classpath);
    }
}

/// The class file of a module descriptor (JVMS 4.1, 4.7.25).
fn module_info(name: &str, requires: &[&str], exports: &[&str]) -> Vec<u8> {
    // Every constant is a UTF-8 entry followed by the entry that names it.
    let packages: Vec<String> = exports.iter().map(|e| e.replace('.', "/")).collect();
    let constants: Vec<(u8, &str)> = [(7, "module-info"), (19, name)]
        .into_iter()
        .chain(requires.iter().map(|r| (19, *r)))
        .chain(packages.iter().map(|p| (20, p.as_str())))
        .collect();
    let entry = |index: usize| 2 * index as u16 + 2;
    let attribute_name = 2 * constants.len() as u16 + 1;
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
    let word = |out: &mut Vec<u8>, word: u16| out.extend(word.to_be_bytes());
    let utf8 = |out: &mut Vec<u8>, text: &str| {
        out.push(1);
        out.extend((text.len() as u16).to_be_bytes());
        out.extend(text.as_bytes());
    };
    word(&mut out, attribute_name + 1);
    for (index, (tag, text)) in constants.iter().enumerate() {
        utf8(&mut out, text);
        out.push(*tag);
        word(&mut out, entry(index) - 1);
    }
    utf8(&mut out, "Module");
    // The access flags, the class, and no superclass, interface or member.
    for value in [0x8000, entry(0), 0, 0, 0, 0, 1, attribute_name] {
        word(&mut out, value);
    }
    let mut module = Vec::new();
    for value in [entry(1), 0, 0, requires.len() as u16] {
        word(&mut module, value);
    }
    for index in 0..requires.len() {
        for value in [entry(2 + index), 0, 0] {
            word(&mut module, value);
        }
    }
    word(&mut module, exports.len() as u16);
    for index in 0..exports.len() {
        for value in [entry(2 + requires.len() + index), 0, 0] {
            word(&mut module, value);
        }
    }
    for _ in ["opens", "uses", "provides"] {
        word(&mut module, 0);
    }
    out.extend((module.len() as u32).to_be_bytes());
    out.extend(module);
    out
}

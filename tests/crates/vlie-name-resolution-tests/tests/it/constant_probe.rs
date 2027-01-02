// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Databases and lookups the constant tests share: the value of a field, of
//! a local variable, and of a Kotlin property, each found by its name.

use std::collections::BTreeMap;
use std::path::Path;

use vlie_core::{KotlinFeatures, KotlinVersion, TargetVersions};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Body, BodyWithSourceMap, ExprId, FunctionLoc, Pat, Stmt, function_body};
use vlie_item_tree::{Item, queries::item_tree};
use vlie_name_resolution::constant::{body_constants, field_constant, kotlin_constant_value};
use vlie_salsa::{
    ClasspathInput, FileId, JarEntry, LanguageVersions, SourceFile, TestDb, TypeId, VlieDatabase,
};
use vlie_type_model::constant::{Constant, UnsignedConstant};

/// The classes of `java.lang` the Java tests name.
const JAVA_LANG: &[&str] = &[
    "package java.lang; public class Object {}",
    "package java.lang; public interface CharSequence {}",
    "package java.lang; public final class String implements CharSequence {
        public int length() { return 0; }
    }",
    "package java.lang; public final class Integer {
        public static final int MAX_VALUE = 0x7fffffff;
        public static final int MIN_VALUE = 0x80000000;
        public static int parseInt(String s) { return 0; }
    }",
    "package java.lang; public final class Float {
        public static final float NaN = 0.0f / 0.0f;
    }",
];

/// The built-in classes of `kotlin` that can type a constant, and those they
/// inherit from.
const KOTLIN_BUILTINS: &str = "package kotlin
open class Any
interface Comparable<in T>
interface CharSequence
abstract class Number
class Boolean : Comparable<Boolean>
class Byte : Number(), Comparable<Byte> { companion object }
class Short : Number(), Comparable<Short> { companion object }
class Char : Comparable<Char> { companion object }
class Int : Number(), Comparable<Int> { companion object }
class Long : Number(), Comparable<Long> { companion object }
class Float : Number(), Comparable<Float> { companion object }
class Double : Number(), Comparable<Double> { companion object }
class String : Comparable<String>, CharSequence
class UByte : Comparable<UByte> { companion object }
class UShort : Comparable<UShort> { companion object }
class UInt : Comparable<UInt> { companion object }
class ULong : Comparable<ULong> { companion object }
";

pub fn java_db(sources: &[&str]) -> TestDb {
    let mut db = TestDb::new();
    for source in JAVA_LANG.iter().chain(sources) {
        db.add_java(source);
    }
    db.seal_workspace();
    db
}

/// A database of Kotlin `sources` and Java `java` at Kotlin `version` with
/// the compiler arguments `args`, and the last of the Kotlin files.
pub fn kotlin_db(
    sources: &[&str],
    java: &[&str],
    version: KotlinVersion,
    args: &[&str],
) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_kotlin(KOTLIN_BUILTINS);
    for source in JAVA_LANG.iter().chain(java) {
        db.add_java(source);
    }
    let files: Vec<_> = sources.iter().map(|s| db.add_kotlin(s).0).collect();
    set_versions(
        &mut db,
        TargetVersions {
            kotlin: version,
            kotlin_features: KotlinFeatures::from_compiler_args(args),
            ..TargetVersions::default()
        },
    );
    db.seal_workspace();
    (db, *files.last().expect("a Kotlin file"))
}

pub fn set_versions(db: &mut TestDb, versions: TargetVersions) {
    let versions = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(versions);
}

/// Puts the fixture jars `names` on the class path.
pub fn add_library(db: &mut TestDb, names: &[&str]) {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jars = names.iter().map(|name| {
        let path = fixtures.join(name);
        let hash = vlie_runtime::hash_archive(&path).expect("a readable fixture jar");
        JarEntry::new(path, *hash.as_bytes())
    });
    let classpath = ClasspathInput::new(db.db(), jars.collect());
    db.db_mut().set_classpath(classpath);
}

/// The class `path` names: a package, if any, then `/`, then the class path.
pub fn class<'db>(db: &'db VlieDatabase, path: &str) -> TypeId<'db> {
    let (package, classes) = path.split_once('/').unwrap_or(("", path));
    let mut names = classes.split('.');
    let outer = vlie_declaration_index::resolve_type_id(db, package, names.next().unwrap())
        .unwrap_or_else(|| panic!("no class {path}"));
    names.fold(outer, |owner, name| {
        vlie_declaration_index::declared_nested_type_id(db, owner, name)
            .unwrap_or_else(|| panic!("no class {path}"))
    })
}

pub fn member_index(db: &VlieDatabase, owner: TypeId<'_>, name: &str) -> u32 {
    vlie_declaration_index::type_decl(db, owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == name)
        .unwrap_or_else(|| panic!("no member {name}"))
        .member_index
}

/// The value of the field `name` of the class `path`, as `from` reads it.
pub fn field_from(db: &VlieDatabase, from: FileId, path: &str, name: &str) -> Option<Constant> {
    let owner = class(db, path);
    field_constant(db, from, owner, member_index(db, owner, name))
}

/// The value of the field `name` of the class `path`, as its own file reads it.
pub fn field(db: &VlieDatabase, path: &str, name: &str) -> Option<Constant> {
    let from = match class(db, path).origin(db) {
        vlie_salsa::DeclOrigin::Source(file) => file,
        other => panic!("{path} has the origin {other:?}"),
    };
    field_from(db, from, path, name)
}

/// The body of the method `name` of the class `path`.
pub fn method<'db>(db: &'db VlieDatabase, path: &str, name: &str) -> FunctionLoc<'db> {
    let owner = class(db, path);
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        panic!("{path} is no source class");
    };
    let source = db.lookup_file(file).unwrap();
    let loc =
        vlie_declaration_index::locate_class_path(item_tree(db, source), &owner.fqn(db).class_path)
            .unwrap();
    FunctionLoc::of_member(db, file, loc, member_index(db, owner, name))
}

/// The initializer of the local variable `name` of `body`.
pub fn initializer<'db>(body: &Body<'db>, name: &str) -> ExprId<'db> {
    body.stmts
        .iter()
        .find_map(|(_, stmt)| {
            let Stmt::Let {
                pat,
                initializer: Some(initializer),
                ..
            } = stmt
            else {
                return None;
            };
            let Pat::Bind { binding, .. } = &body.pats[*pat] else {
                return None;
            };
            (body.bindings[*binding].name == name).then_some(*initializer)
        })
        .unwrap_or_else(|| panic!("no local {name}"))
}

/// The value of the initializer of the local `name` in the Java body `func`.
pub fn local(db: &VlieDatabase, func: FunctionLoc<'_>, name: &str) -> Option<Constant> {
    let initializer = initializer(&function_body(db, func).body, name);
    body_constants(db, func).get(initializer).cloned()
}

/// The values of Java `expressions`, each the initializer of a local of one
/// method of a class whose other members are `context`.
pub fn java_values(context: &str, expressions: &[&str]) -> Vec<Option<Constant>> {
    let locals: String = expressions
        .iter()
        .enumerate()
        .map(|(index, expression)| format!("Object v{index} = {expression};\n"))
        .collect();
    let db = java_db(&[&format!(
        "class C {{\n{context}\nvoid m() {{\n{locals}}}\n}}\n"
    )]);
    let db = db.db();
    let func = method(db, "C", "m");
    (0..expressions.len())
        .map(|index| local(db, func, &format!("v{index}")))
        .collect()
}

/// Checks that each Java expression of `cases` has the value beside it.
pub fn assert_java(context: &str, cases: &[(&str, Constant)]) {
    let expressions: Vec<_> = cases.iter().map(|(expression, _)| *expression).collect();
    for ((expression, expected), value) in cases.iter().zip(java_values(context, &expressions)) {
        assert_eq!(value.as_ref(), Some(expected), "{expression}");
    }
}

/// Checks that none of the Java `expressions` is a constant expression.
pub fn assert_no_java(context: &str, expressions: &[&str]) {
    for (expression, value) in expressions.iter().zip(java_values(context, expressions)) {
        assert_eq!(value, None, "{expression}");
    }
}

/// The body of the top-level Kotlin property `name` of `file` and the
/// property's initializer.
pub fn property<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    name: &str,
) -> (FunctionLoc<'db>, std::sync::Arc<BodyWithSourceMap<'db>>) {
    let index = item_tree(db, file)
        .items
        .iter()
        .position(|item| matches!(item, Item::Property(p) if p.name.as_str() == name))
        .unwrap_or_else(|| panic!("no property {name}"));
    let loc = ItemLoc::top_level(u32::try_from(index).unwrap());
    let func = FunctionLoc::of_member(db, file.file_id(db), loc, 0);
    (func, function_body(db, func))
}

/// The value of the top-level `const val` `name` of `file`.
pub fn const_val(db: &VlieDatabase, file: SourceFile, name: &str) -> Option<Constant> {
    let facade = vlie_declaration_index::source_facade(db, file).expect("a file facade");
    let index = item_tree(db, file)
        .items
        .iter()
        .position(|item| matches!(item, Item::Property(p) if p.name.as_str() == name))
        .unwrap_or_else(|| panic!("no property {name}"));
    field_constant(db, file.file_id(db), facade, u32::try_from(index).unwrap())
}

/// The Kotlin sources of one test: a file `header` heads, in which each case
/// is a property, and the files beside it.
pub struct Kotlin<'a> {
    pub header: &'a str,
    pub sources: &'a [&'a str],
    pub java: &'a [&'a str],
    pub version: KotlinVersion,
    pub args: &'a [&'a str],
}

impl Default for Kotlin<'_> {
    fn default() -> Self {
        Self {
            header: "",
            sources: &[],
            java: &[],
            version: KotlinVersion::V2_5,
            args: &[],
        }
    }
}

impl Kotlin<'_> {
    /// The value kotlinc stores for `const val` of each of `declarations`,
    /// which start after the property's name.
    pub fn stored(&self, declarations: &[&str]) -> Vec<Option<Constant>> {
        self.values("const val", declarations, |db, file, name| {
            const_val(db, file, name)
        })
    }

    /// The value of the initializer of an ordinary property.
    pub fn computed(&self, initializers: &[&str]) -> Vec<Option<Constant>> {
        self.values("val", initializers, |db, file, name| {
            let (func, body) = property(db, file, name);
            kotlin_constant_value(db, func, body.body.body_expr.unwrap())
        })
    }

    fn values(
        &self,
        keyword: &str,
        declarations: &[&str],
        value: impl Fn(&VlieDatabase, SourceFile, &str) -> Option<Constant>,
    ) -> Vec<Option<Constant>> {
        let mut text = format!("{}\n", self.header);
        for (index, declaration) in declarations.iter().enumerate() {
            text.push_str(&format!("{keyword} v{index}{declaration}\n"));
        }
        let mut sources = self.sources.to_vec();
        sources.push(&text);
        let (db, file) = kotlin_db(&sources, self.java, self.version, self.args);
        let db = db.db();
        (0..declarations.len())
            .map(|index| value(db, file, &format!("v{index}")))
            .collect()
    }

    pub fn assert_stored(&self, cases: &[(&str, Constant)]) {
        let declarations: Vec<_> = cases.iter().map(|(declaration, _)| *declaration).collect();
        for ((declaration, expected), value) in cases.iter().zip(self.stored(&declarations)) {
            assert_eq!(value.as_ref(), Some(expected), "const val{declaration}");
        }
    }

    pub fn assert_not_stored(&self, declarations: &[&str]) {
        for (declaration, value) in declarations.iter().zip(self.stored(declarations)) {
            assert_eq!(value, None, "const val{declaration}");
        }
    }
}

pub fn string(text: &str) -> Constant {
    Constant::String(text.into())
}

pub fn character(c: char) -> Constant {
    Constant::Char(u16::try_from(u32::from(c)).expect("one UTF-16 unit"))
}

pub fn uint(value: u32) -> Constant {
    Constant::Unsigned(UnsignedConstant::Int(value))
}

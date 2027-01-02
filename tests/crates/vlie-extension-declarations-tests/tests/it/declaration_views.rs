// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The extension model of library declarations: what a class file and its
//! Kotlin metadata say of the sources in `fixtures/library-kinds`.

use vlie_declaration_index::{ClassViewKey, TypeAliasLoc, kotlin_builtin_type_id};
use vlie_extension_abi::{ClassDecl, Declaration};
use vlie_extension_declarations::{
    alias_declaration, class_declaration, declared_member_declaration,
};
use vlie_salsa::TestDb;

use crate::support::*;

fn library() -> TestDb {
    let mut db = TestDb::new();
    db.add_java("class Reader {}");
    set_classpath(&mut db, vec![library_kinds()]);
    db.seal_workspace();
    db
}

fn class(db: &TestDb, package: &str, path: &str) -> Option<ClassDecl> {
    class_declaration(db.db(), ClassViewKey::POOL, library_type(db, package, path))
}

/// The lines of the class `path`, with the package of its own library and
/// the packages every file of its language imports left out.
fn lines(db: &TestDb, package: &str, path: &str) -> Vec<String> {
    let class = class(db, package, path).unwrap_or_else(|| panic!("no {package}.{path}"));
    let own = format!("{package}.");
    class_lines(&class)
        .iter()
        .map(|line| {
            [&own, "java.lang.", "java.util.", "kotlin.collections."]
                .iter()
                .fold(line.clone(), |line, prefix| line.replace(*prefix, ""))
        })
        .collect()
}

/// A Java class file keeps every modifier of JVMS 4.1, 4.5 and 4.6 that is
/// also one of the source. The constructor of a class that writes none is
/// in the class file, and so are a record's and an enum's own members.
#[test]
fn a_java_class_file_has_the_declarations_of_its_source() {
    let db = library();
    for (path, expected) in [
        (
            "Kinds",
            &[
                "public abstract class lib.java/Kinds<T: Number & Runnable, U> [abstract] \
                 extends Base<String> implements java.io.Serializable \
                 implements Comparable<Kinds<T, U>>",
                "#0 field public int LIMIT = [static, final]",
                "#1 field protected long stamp [volatile]",
                "#2 field package U cache",
                "#3 field @Deprecated:Deprecated private int secret [static]",
                "#4 constructor protected (int p0) throws java.io.IOException",
                "#5 constructor private <N>(N p0, List<U> p1)",
                "#6 method public open <X: Exception>find(Map<String, ? extends T>[] p0, int p1): \
                 List<? super X> throws X, java.io.IOException",
                "#7 method public open start(): void [static]",
                "#8 method @Deprecated:Deprecated protected abstract describe(List<?> p0): String \
                 [abstract]",
                "#9 method public final done(): boolean [final]",
                "#10 method private final hidden(): void",
                "#11 method package open anonymous(): Object",
                "#0 class Inner",
                "#1 enum Level",
                "#2 annotation Mark",
                "#3 record Point",
                "#4 class Round",
                "#5 interface Shape",
            ][..],
        ),
        (
            "Kinds.Level",
            &[
                "package final enum lib.java/Kinds.Level [final]",
                "#4 constructor private ()",
                "#2 method public open values(): Kinds.Level[] [static]",
                "#3 method public open valueOf(String p0): Kinds.Level [static]",
            ],
        ),
        (
            "Kinds.Point",
            &[
                "protected final record lib.java/Kinds.Point [final] implements Runnable",
                "component int x",
                "component List<String> names",
                "#0 field private int x [final]",
                "#1 field private List<String> names [final]",
                "#2 constructor protected (int x, List<String> names)",
                "#3 method public open run(): void",
                "#4 method public final toString(): String [final]",
                "#5 method public final hashCode(): int [final]",
                "#6 method public final equals(Object p0): boolean [final]",
                "#7 method public open x(): int",
                "#8 method public open names(): List<String>",
            ],
        ),
        (
            "Kinds.Mark",
            &[
                "private abstract annotation lib.java/Kinds.Mark [abstract]",
                "#0 method public abstract note(): String [abstract]",
                "#1 method public abstract types(): Class<?>[] [abstract]",
            ],
        ),
        (
            "Kinds.Shape",
            &[
                "public sealed interface lib.java/Kinds.Shape [abstract, sealed] \
                 implements Runnable implements Cloneable",
                "#0 field public int SIDES = [static, final]",
                "#1 method public abstract area(): int [abstract]",
                "#2 method public open twice(): int",
                "#3 method public open make(): void [static]",
            ],
        ),
        (
            "Kinds.Round",
            &[
                "package final class lib.java/Kinds.Round [final] implements Kinds.Shape",
                "#0 constructor package ()",
                "#1 method public open area(): int",
                "#2 method public open run(): void",
            ],
        ),
        (
            "Kinds.Inner",
            &[
                "@Deprecated:Deprecated package open class lib.java/Kinds.Inner",
                "#0 constructor package ()",
            ],
        ),
        // Compiled with `-parameters`, so its parameters have names.
        (
            "Named",
            &[
                "public open class lib.java/Named",
                "#0 constructor public (String label)",
                "#1 method public open sum(int left, int right): int",
            ],
        ),
        (
            "Base",
            &[
                "package open class lib.java/Base<B>",
                "#0 constructor package ()",
            ],
        ),
    ] {
        assert_eq!(lines(&db, "lib.java", path), expected, "{path}");
    }
}

/// Metadata gives a Kotlin class its kind, its modality and its supertypes
/// as Kotlin names them, whatever its class file shows to Java.
#[test]
fn metadata_gives_a_kotlin_class_its_header() {
    let db = library();
    for (path, expected) in [
        // The class file says abstract, as each interface's does.
        ("Mark", "public final annotation lib.kotlin/Mark [abstract]"),
        ("Level", "public final enum lib.kotlin/Level [final]"),
        ("Single", "public final object lib.kotlin/Single [final]"),
        ("Id", "public final value_class lib.kotlin/Id [final]"),
        (
            "Act",
            "public abstract fun_interface lib.kotlin/Act [abstract]",
        ),
        (
            "Source",
            "public abstract interface lib.kotlin/Source<T> [abstract]",
        ),
        (
            "Shape",
            "public sealed class lib.kotlin/Shape [abstract, sealed]",
        ),
        (
            "Shape.Round",
            "public final class lib.kotlin/Shape.Round [final] extends Shape!",
        ),
        // `@JvmRecord` makes the class file a record and the class none.
        ("Rec", "public final class lib.kotlin/Rec [final]"),
        // Java's name of the superclass is `java.lang.Throwable`.
        (
            "Failure",
            "public final class lib.kotlin/Failure [final] extends kotlin.Throwable! \
             implements Act! implements kotlin.Comparable<Failure!>!",
        ),
        (
            "Host",
            "@Deprecated:kotlin.Deprecated public abstract class lib.kotlin/Host<T: kotlin.Any!> \
             [abstract] implements Act! implements Source<T!>!",
        ),
        (
            "Host.Maker",
            "public final companion_object lib.kotlin/Host.Maker [final]",
        ),
        (
            "Host.Part",
            "public final class lib.kotlin/Host.Part [final]",
        ),
    ] {
        assert_eq!(lines(&db, "lib.kotlin", path)[0], expected, "{path}");
    }
}

/// A member has Kotlin's types, receiver and parameter names where metadata
/// describes it, and the JVM member that implements it is there as well.
#[test]
fn metadata_gives_the_members_their_kotlin_types() {
    let db = library();
    let host = lines(&db, "lib.kotlin", "Host");
    for expected in [
        "val protected final item: T! [final]",
        "var public final late: kotlin.String! [lateinit, final]",
        "val @Deprecated:kotlin.Deprecated public final kotlin.String?.width: kotlin.Int! [final]",
        "val private final hidden: kotlin.Int! [final]",
        "constructor public (T! item)",
        "constructor internal (T! item, kotlin.Int! count)",
        "method protected final getItem(): T! [final]",
        "method @Deprecated:kotlin.Deprecated public final <R: T!>List<R!>!.\
         convert((suspend (kotlin.Int!)->R?)! each): kotlin.Array<? extends R!>? [final]",
        "method private final own(): kotlin.Unit! [final]",
        "method protected abstract make(kotlin.Array<? extends kotlin.String!>! names): \
         kotlin.Unit! [abstract]",
        "companion_object Maker",
        "class Part",
    ] {
        assert!(
            host.iter().any(|line| line
                .split_once(' ')
                .is_some_and(|(_, line)| line == expected)),
            "no `{expected}` in {host:#?}"
        );
    }
    // A name only one side has is there once.
    for (member, count) in [
        ("convert(", 1),
        ("getItem(", 1),
        (" width", 0),
        (".width:", 1),
    ] {
        let found = host.iter().filter(|line| line.contains(member)).count();
        assert_eq!(found, count, "{member}");
    }
}

/// A member by its index is the one the class lists under that index.
#[test]
fn a_library_member_is_the_one_its_class_lists() {
    let db = library();
    for (package, path) in [
        ("lib.java", "Kinds"),
        ("lib.java", "Kinds.Point"),
        ("lib.kotlin", "Host"),
        ("lib.kotlin", "Level"),
    ] {
        let listed = class(&db, package, path).expect("the class");
        let owner = library_type(&db, package, path);
        let member = |slot| declared_member_declaration(db.db(), ClassViewKey::POOL, owner, slot);
        for field in listed.fields {
            let found = member(field.slot);
            assert_eq!(found, Some(Declaration::Field(Box::new(field))), "{path}");
        }
        for property in listed.properties {
            let found = member(property.slot);
            assert_eq!(
                found,
                Some(Declaration::Property(Box::new(property))),
                "{path}"
            );
        }
        for method in listed.methods {
            let found = member(method.slot);
            assert_eq!(found, Some(Declaration::Method(Box::new(method))), "{path}");
        }
        for constructor in listed.constructors {
            let found = member(constructor.slot);
            let constructor = Declaration::Constructor(Box::new(constructor));
            assert_eq!(found, Some(constructor), "{path}");
        }
        assert_eq!(member(1000), None, "{path}");
    }
    // A constant is a field to the JVM, and its enum doesn't list it.
    let level = library_type(&db, "lib.java", "Kinds.Level");
    let constant = |slot| {
        declared_member_declaration(db.db(), ClassViewKey::POOL, level, slot)
            .map(|member| declaration_text(&member))
    };
    assert_eq!(constant(0).as_deref(), Some("#0 constant LOW"));
    assert_eq!(
        constant(1).as_deref(),
        Some("#1 constant @Deprecated:java.lang.Deprecated HIGH")
    );
}

/// A top-level function or property is a member of a facade, which is no
/// class of Kotlin's and has no model of its own.
#[test]
fn a_member_of_a_file_facade_is_a_top_level_declaration() {
    let db = library();
    assert_eq!(class(&db, "lib.kotlin", "TopsKt"), None);
    let facade = library_type(&db, "lib.kotlin", "TopsKt");
    let members: Vec<_> = (0..)
        .map_while(|slot| declared_member_declaration(db.db(), ClassViewKey::POOL, facade, slot))
        .map(|member| declaration_text(&member))
        .collect();
    assert_eq!(
        members,
        [
            "#0 field private int count [static]",
            "function public lib.kotlin/<T: kotlin.Comparable<T!>!>kotlin.collections.List<T!>!.\
             top(kotlin.Int! limit): T? [static, final]",
            "function @Deprecated:kotlin.Deprecated internal lib.kotlin/idle(): kotlin.Unit! \
             [static, final]",
            "function public lib.kotlin/getCount(): int [static, final]",
            "function public lib.kotlin/setCount(int p0): void [static, final]",
            "#5 var public final count: kotlin.Int! [static, final]",
        ]
    );
}

#[test]
fn a_library_alias_is_read_from_its_facade() {
    let db = library();
    let alias = |index| {
        let loc = TypeAliasLoc::Library {
            facade: library_type(&db, "lib.kotlin", "TopsKt"),
            index,
        };
        alias_declaration(db.db(), ClassViewKey::POOL, loc).map(|alias| alias_text(&alias))
    };
    let mut found: Vec<_> = (0..).map_while(alias).collect();
    found.sort();
    assert_eq!(
        found,
        [
            "alias @Deprecated:kotlin.Deprecated internal lib.kotlin/Pairs<A, B> = \
             kotlin.collections.Map<A!, kotlin.collections.List<B!>!>!",
            "alias public lib.kotlin/Names = kotlin.collections.List<kotlin.String!>!",
        ]
    );
    // A class has no alias at any index.
    let loc = TypeAliasLoc::Library {
        facade: library_type(&db, "lib.kotlin", "Host"),
        index: 0,
    };
    assert_eq!(alias_declaration(db.db(), ClassViewKey::POOL, loc), None);
}

/// Without a Kotlin library on the class path, the builtins have the headers
/// the Kotlin specification gives them.
#[test]
fn a_builtin_has_the_header_of_its_specification() {
    let (db, _) = TestDb::single_java("class Reader {}");
    for (name, expected) in [
        ("Any", "public open class kotlin/Any [open]"),
        (
            "Enum",
            "public abstract class kotlin/Enum<T0: kotlin.Enum<T0>!> [abstract] \
             implements kotlin.Comparable<T0>!",
        ),
        (
            "List",
            "public abstract interface kotlin.collections/List<T0> \
             implements kotlin.collections.Collection<T0>!",
        ),
        (
            "Int",
            "public final class kotlin/Int extends kotlin.Number \
             implements kotlin.Comparable<kotlin.Int>!",
        ),
        ("Annotation", "public abstract interface kotlin/Annotation"),
        (
            "Comparable",
            "public abstract interface kotlin/Comparable<T0>",
        ),
        (
            "String",
            "public final class kotlin/String implements kotlin.Comparable<kotlin.String>! \
             implements kotlin.CharSequence!",
        ),
        ("Throwable", "public open class kotlin/Throwable [open]"),
    ] {
        let id = kotlin_builtin_type_id(db.db(), name).expect("a builtin");
        let class = class_declaration(db.db(), ClassViewKey::POOL, id).expect("its model");
        assert_eq!(head_text(&class), expected, "{name}");
    }
}

/// A name no library declares has no model, and neither has a member of it.
#[test]
fn a_name_no_library_declares_has_no_model() {
    let db = library();
    for (package, path) in [
        ("lib.java", "Missing"),
        ("lib.java", "Kinds.Missing"),
        ("lib.other", "Kinds"),
    ] {
        assert_eq!(class(&db, package, path), None, "{package}.{path}");
        let owner = library_type(&db, package, path);
        let member = declared_member_declaration(db.db(), ClassViewKey::POOL, owner, 0);
        assert_eq!(member, None, "{package}.{path}");
    }
}

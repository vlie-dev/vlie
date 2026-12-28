// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types the Kotlin language itself defines, for a compilation whose
//! classpath has no standard library to declare them.
//!
//! The stand-ins give Kotlin's core types a stable identity, their variance
//! and their supertypes with the type arguments they pass them, so type
//! compatibility is decided the same way with and without the library. They
//! declare no members.

use std::sync::Arc;

use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use crate::declaration_resolver::DirectSupertypes;
use crate::item_tree::TypeRef;

use super::{
    BuildMembersToken, CompanionFact, DeclKind, DeclProvider, MemberDecl, SourceLocation,
    SupertypeTypeArg, TypeParamDecl,
};
use crate::item_tree::{Modifiers, Name, Variance, Visibility};

/// One type argument a builtin passes a supertype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Argument {
    /// The builtin's own type parameter at this index.
    Own(u16),
    /// The builtin itself, as `Int` is a `Comparable<Int>`.
    Itself,
}

/// A supertype by simple name, with the type arguments it is given.
type Supertype = (&'static str, &'static [Argument]);

/// A builtin's shape.
#[derive(Debug, PartialEq, Eq)]
struct Builtin {
    name: &'static str,
    kind: DeclKind,
    superclass: Option<&'static str>,
    interfaces: &'static [Supertype],
    /// The variance of each type parameter.
    type_params: &'static [Variance],
}

/// The builtins of each package, in resolution order.
const PACKAGES: &[(&str, &[Builtin])] = &[
    ("kotlin", KOTLIN),
    ("kotlin.collections", COLLECTIONS),
    ("kotlin.sequences", SEQUENCES),
];

/// The function classes, one for each arity, by the name each begins with.
/// No source names one by accident, so they are searched apart from the rest.
const FUNCTION_CLASSES: &[(&str, &str, &[Builtin])] = &[
    ("Function", "kotlin", FUNCTIONS),
    ("SuspendFunction", "kotlin.coroutines", SUSPEND_FUNCTIONS),
];

const fn class(name: &'static str, interfaces: &'static [Supertype]) -> Builtin {
    Builtin {
        name,
        kind: DeclKind::Class,
        superclass: Some("Any"),
        interfaces,
        type_params: &[],
    }
}

const fn number(name: &'static str) -> Builtin {
    Builtin {
        superclass: Some("Number"),
        ..class(name, COMPARABLE_TO_ITSELF)
    }
}

/// An unsigned number, a value class over the signed one.
const fn unsigned(name: &'static str) -> Builtin {
    Builtin {
        kind: DeclKind::ValueClass,
        ..class(name, COMPARABLE_TO_ITSELF)
    }
}

/// An array of unsigned numbers, a value class that is a collection of them.
const fn unsigned_array(name: &'static str) -> Builtin {
    Builtin {
        kind: DeclKind::ValueClass,
        ..class(name, &[])
    }
}

const fn interface(
    name: &'static str,
    interfaces: &'static [Supertype],
    type_params: &'static [Variance],
) -> Builtin {
    Builtin {
        name,
        kind: DeclKind::Interface,
        superclass: Some("Any"),
        interfaces,
        type_params,
    }
}

const COMPARABLE_TO_ITSELF: &[Supertype] = &[("Comparable", &[Argument::Itself])];
const OWN: &[Argument] = &[Argument::Own(0)];
const IN: &[Variance] = &[Variance::Contravariant];
const OUT: &[Variance] = &[Variance::Covariant];
const INV: &[Variance] = &[Variance::Invariant];

const KOTLIN: &[Builtin] = &[
    Builtin {
        superclass: None,
        ..class("Any", &[])
    },
    interface("Annotation", &[], &[]),
    Builtin {
        type_params: INV,
        ..class("Enum", &[("Comparable", OWN)])
    },
    Builtin {
        kind: DeclKind::Object,
        ..class("Unit", &[])
    },
    class("Nothing", &[]),
    class("Throwable", &[]),
    class("Number", &[]),
    number("Int"),
    number("Long"),
    number("Short"),
    number("Byte"),
    number("Double"),
    number("Float"),
    class("Char", COMPARABLE_TO_ITSELF),
    class("Boolean", COMPARABLE_TO_ITSELF),
    unsigned("UInt"),
    unsigned("ULong"),
    unsigned("UShort"),
    unsigned("UByte"),
    interface("CharSequence", &[], &[]),
    interface("Comparable", &[], IN),
    interface("Function", &[], OUT),
    class(
        "String",
        &[("Comparable", &[Argument::Itself]), ("CharSequence", &[])],
    ),
    Builtin {
        type_params: INV,
        ..class("Array", &[])
    },
    class("IntArray", &[]),
    class("LongArray", &[]),
    class("ShortArray", &[]),
    class("ByteArray", &[]),
    class("DoubleArray", &[]),
    class("FloatArray", &[]),
    class("CharArray", &[]),
    class("BooleanArray", &[]),
    unsigned_array("UIntArray"),
    unsigned_array("ULongArray"),
    unsigned_array("UShortArray"),
    unsigned_array("UByteArray"),
];

/// The variances of the widest function class's type parameters, whose tail
/// is any narrower one's: each parameter type is `in` and the result `out`.
const FUNCTION_VARIANCES: &[Variance] = &{
    let mut variances = [Variance::Contravariant; MAX_FUNCTION_ARITY + 1];
    variances[MAX_FUNCTION_ARITY] = Variance::Covariant;
    variances
};
const MAX_FUNCTION_ARITY: usize = 22;

/// The classes `name`N for each arity N, each a `kotlin.Function<R>` of its
/// last type parameter.
macro_rules! function_classes {
    ($name:literal: $($arity:literal)*) => {
        &[$(interface(
            concat!($name, $arity),
            &[("Function", &[Argument::Own($arity)])],
            FUNCTION_VARIANCES.split_at(MAX_FUNCTION_ARITY - $arity).1,
        )),*]
    };
}

const FUNCTIONS: &[Builtin] = function_classes!(
    "Function": 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22);
const SUSPEND_FUNCTIONS: &[Builtin] = function_classes!(
    "SuspendFunction": 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22);

const COLLECTIONS: &[Builtin] = &[
    interface("Iterable", &[], OUT),
    interface("MutableIterable", &[("Iterable", OWN)], OUT),
    interface("Collection", &[("Iterable", OWN)], OUT),
    interface(
        "MutableCollection",
        &[("Collection", OWN), ("MutableIterable", OWN)],
        INV,
    ),
    interface("List", &[("Collection", OWN)], OUT),
    interface(
        "MutableList",
        &[("List", OWN), ("MutableCollection", OWN)],
        INV,
    ),
    interface("Set", &[("Collection", OWN)], OUT),
    interface(
        "MutableSet",
        &[("Set", OWN), ("MutableCollection", OWN)],
        INV,
    ),
    interface("Map", &[], &[Variance::Invariant, Variance::Covariant]),
    interface(
        "MutableMap",
        &[("Map", &[Argument::Own(0), Argument::Own(1)])],
        &[Variance::Invariant, Variance::Invariant],
    ),
    interface("Iterator", &[], OUT),
    interface("MutableIterator", &[("Iterator", OWN)], OUT),
    interface("ListIterator", &[("Iterator", OWN)], OUT),
    interface(
        "MutableListIterator",
        &[("ListIterator", OWN), ("MutableIterator", OWN)],
        INV,
    ),
];

const SEQUENCES: &[Builtin] = &[interface("Sequence", &[], OUT)];

/// The builtins whose standard library declaration has a `Companion` object
/// (`Int.Companion`, `String.Companion`, ...).
const WITH_COMPANION: &[&str] = &[
    "Byte", "Short", "Int", "Long", "Float", "Double", "Char", "Boolean", "String", "Enum",
    "UByte", "UShort", "UInt", "ULong",
];

/// The builtin named `name`, with its package.
fn builtin_named(name: &str) -> Option<(&'static str, &'static Builtin)> {
    if name.ends_with(|c: char| c.is_ascii_digit()) {
        return FUNCTION_CLASSES
            .iter()
            .filter(|(prefix, ..)| name.starts_with(prefix))
            .find_map(|&(_, package, classes)| {
                Some((package, classes.iter().find(|b| b.name == name)?))
            });
    }
    PACKAGES.iter().find_map(|&(package, builtins)| {
        let builtin = builtins.iter().find(|b| b.name == name)?;
        Some((package, builtin))
    })
}

/// The modeled declaration of the class `fqn`, when it is a builtin.
pub(crate) fn builtin_of(fqn: &FqName) -> Option<KotlinBuiltinDecl> {
    let [name] = &fqn.class_path[..] else {
        return None;
    };
    builtin_named(name)
        .filter(|(package, _)| fqn.package.as_str() == *package)
        .map(|(package, builtin)| KotlinBuiltinDecl { package, builtin })
}

/// Whether the class `fqn` is a Kotlin builtin type modeled without a
/// classpath.
pub fn is_kotlin_builtin(fqn: &FqName) -> bool {
    builtin_of(fqn).is_some()
}

/// The simple names of the Kotlin builtin types a completion offers, each of
/// which [`kotlin_builtin_type_id`] resolves. A `FunctionN`, which source
/// writes as a function type, isn't one.
pub fn kotlin_builtin_names() -> impl Iterator<Item = &'static str> {
    PACKAGES
        .iter()
        .flat_map(|(_, builtins)| builtins.iter().map(|b| b.name))
}

/// The class the Kotlin builtin type `name` is, or `None` when no builtin has
/// that name: its declaration on the classpath, and the modeled one, which
/// has no members, where no library declares it.
pub fn kotlin_builtin_type_id<'db>(db: &'db dyn Db, name: &str) -> Option<TypeId<'db>> {
    declared_or_modeled(db, name, |package| {
        crate::decl_queries::classpath_type_id(db, package, name)
    })
}

/// The class the Kotlin builtin type `name` is to the file `from`. The
/// sources of the standard library declare the builtins themselves, so a
/// declaration in the workspace that `from` sees comes first.
pub fn kotlin_builtin_type_id_from<'db>(
    db: &'db dyn Db,
    from: vlie_common::FileId,
    name: &str,
) -> Option<TypeId<'db>> {
    declared_or_modeled(db, name, |package| {
        crate::resolve_type_id_from(db, from, package, name)
    })
}

/// The class the Kotlin builtin type `name` is to `view`'s reader, as
/// [`kotlin_builtin_type_id_from`] finds it for a file.
pub fn kotlin_builtin_type_id_in_view<'db>(
    db: &'db dyn Db,
    view: crate::ClassViewKey<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    declared_or_modeled(db, name, |package| {
        crate::resolve_type_id_in_view(db, view, package, name)
    })
}

/// The builtin `name` as `declared` finds it in its package, or else as it
/// is modeled.
fn declared_or_modeled<'db>(
    db: &'db dyn Db,
    name: &str,
    declared: impl FnOnce(&str) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    let (package, _) = builtin_named(name)?;
    declared(package).or_else(|| {
        Some(TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments(package, &[name]),
        ))
    })
}

/// The modeled declaration of a Kotlin builtin type.
#[derive(Debug, PartialEq, Eq)]
pub struct KotlinBuiltinDecl {
    package: &'static str,
    builtin: &'static Builtin,
}

impl KotlinBuiltinDecl {
    /// The builtins the modeled declaration names.
    pub(super) fn supertypes<'db>(&self, db: &'db dyn Db) -> DirectSupertypes<'db> {
        let named = |name: &str| kotlin_builtin_type_id(db, name);
        DirectSupertypes {
            superclass: self.builtin.superclass.and_then(named),
            interfaces: self
                .builtin
                .interfaces
                .iter()
                .filter_map(|(name, _)| named(name))
                .collect(),
            complete: true,
        }
    }
}

/// The reference that names the builtin `name` with its package.
fn written_builtin(name: &str) -> TypeRef {
    let package = builtin_named(name).map_or("kotlin", |(package, _)| package);
    TypeRef::named(
        package.split('.').map(Name::new).collect::<Vec<_>>(),
        Name::new(name),
    )
}

impl DeclProvider for KotlinBuiltinDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        FqName::from_segments(self.package, &[self.builtin.name])
    }
    fn kind(&self, _db: &dyn Db) -> DeclKind {
        self.builtin.kind
    }
    fn visibility(&self, _db: &dyn Db) -> Visibility {
        Visibility::Public
    }
    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        Modifiers::EMPTY
    }
    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]> {
        self.builtin
            .type_params
            .iter()
            .enumerate()
            .map(|(i, &variance)| TypeParamDecl {
                name: Name::new(format!("T{i}")),
                bounds: Box::new([]),
                variance,
                is_reified: false,
            })
            .collect()
    }
    fn superclass(&self) -> Option<TypeRef> {
        self.builtin.superclass.map(written_builtin)
    }
    fn interfaces(&self) -> Box<[TypeRef]> {
        self.builtin
            .interfaces
            .iter()
            .map(|(name, _)| written_builtin(name))
            .collect()
    }
    fn supertype_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[SupertypeTypeArg<'db>]> {
        let supertype = supertype.fqn(db);
        let Some((_, arguments)) = self
            .builtin
            .interfaces
            .iter()
            .find(|(name, _)| supertype.class_path.last().is_some_and(|last| last == name))
        else {
            return Arc::from([]);
        };
        arguments
            .iter()
            .filter_map(|argument| match argument {
                Argument::Own(index) => Some(SupertypeTypeArg::OwnTypeParam(*index)),
                Argument::Itself => {
                    let class = kotlin_builtin_type_id(db, self.builtin.name)?;
                    Some(SupertypeTypeArg::Concrete(class, Arc::from([]), None).stated(false))
                }
            })
            .collect()
    }
    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        Arc::from([])
    }
    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }
    fn companion_fact(&self, _db: &dyn Db) -> CompanionFact {
        if WITH_COMPANION.contains(&self.builtin.name) {
            CompanionFact::Declared(Name::new("Companion"))
        } else {
            CompanionFact::Absent
        }
    }
    fn underlying_type(&self, _db: &dyn Db) -> Option<u32> {
        None
    }
    fn annotations(&self, _db: &dyn Db) -> Arc<[crate::Annotation]> {
        Arc::from([])
    }
    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }
    fn origin(&self) -> DeclOrigin {
        DeclOrigin::Error
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn every_builtin_resolves_in_its_own_package_with_known_supertypes() {
        let db = TestDb::new();
        let db = db.db();
        let functions = FUNCTION_CLASSES.iter().map(|(_, p, b)| (p, b));
        for (package, builtins) in PACKAGES.iter().map(|(p, b)| (p, b)).chain(functions) {
            for builtin in *builtins {
                let id = kotlin_builtin_type_id(db, builtin.name).expect("a builtin resolves");
                assert_eq!(id.fqn(db).package.as_str(), *package, "{}", builtin.name);
                let decl = crate::type_decl(db, id);
                assert_eq!(decl.kind(db), builtin.kind, "{}", builtin.name);
                let supertypes = decl.binary_supertypes(db).unwrap();
                assert!(supertypes.complete, "{}", builtin.name);
                assert_eq!(supertypes.superclass.is_none(), builtin.name == "Any");
                assert_eq!(supertypes.interfaces.len(), builtin.interfaces.len());
                for supertype in supertypes.interfaces.iter() {
                    let expected = crate::type_decl(db, *supertype).type_params(db).len();
                    let given = decl.supertype_type_args(db, *supertype).len();
                    assert_eq!(given, expected, "{}", builtin.name);
                }
            }
        }
    }

    #[test]
    fn a_mutable_collection_is_invariant_and_a_read_only_one_covariant() {
        let db = TestDb::new();
        let db = db.db();
        let variance = |name| {
            let id = kotlin_builtin_type_id(db, name).expect("a builtin resolves");
            crate::type_decl(db, id).type_params(db)[0].variance
        };
        assert_eq!(variance("List"), Variance::Covariant);
        assert_eq!(variance("MutableList"), Variance::Invariant);
        assert_eq!(variance("Comparable"), Variance::Contravariant);
        assert_eq!(variance("Sequence"), Variance::Covariant);
    }

    #[test]
    fn a_function_class_takes_its_parameters_and_gives_its_result() {
        let db = TestDb::new();
        let db = db.db();
        let id = kotlin_builtin_type_id(db, "Function2").expect("a builtin resolves");
        let decl = crate::type_decl(db, id);
        let variances: Vec<_> = decl.type_params(db).iter().map(|p| p.variance).collect();
        assert_eq!(
            variances,
            [
                Variance::Contravariant,
                Variance::Contravariant,
                Variance::Covariant
            ]
        );
        let function = decl.binary_supertypes(db).unwrap().interfaces[0];
        assert_eq!(
            *decl.supertype_type_args(db, function),
            [SupertypeTypeArg::OwnTypeParam(2)]
        );
        assert!(kotlin_builtin_type_id(db, "Function99").is_none());
    }

    #[test]
    fn a_class_of_another_package_with_a_builtin_name_is_no_builtin() {
        assert!(!is_kotlin_builtin(&FqName::from_segments(
            "java.util",
            &["List"]
        )));
        assert!(!is_kotlin_builtin(&FqName::from_segments(
            "kotlin",
            &["List"]
        )));
        assert!(is_kotlin_builtin(&FqName::from_segments(
            "kotlin.collections",
            &["List"]
        )));
    }

    #[test]
    fn stdlib_less_list_standin_has_collections_fqn() {
        let db = TestDb::new();
        let db = db.db();
        let id = kotlin_builtin_type_id(db, "List").expect("List resolves as stand-in");
        assert_eq!(id.origin(db), DeclOrigin::Error);
        let expected = FqName::from_segments("kotlin.collections", &["List"]);
        assert_eq!(id.fqn(db), expected);
        assert_eq!(crate::type_decl(db, id).fqn(db), expected);
    }

    #[test]
    fn sequence_resolves_to_stdlib_declaration() {
        let Some(jar_path) = vlie_stubs::detect_kotlin_stdlib() else {
            vlie_common::testing::lacks("the Kotlin standard library jar", false);
            return;
        };
        let mut db = TestDb::new();
        let entry = vlie_salsa::JarEntry::new(jar_path, [0u8; 16]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([entry]));
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();

        let db = db.db();
        let id = kotlin_builtin_type_id(db, "Sequence").expect("Sequence resolves");
        assert_eq!(id.origin(db), DeclOrigin::Bytecode);
        assert_eq!(
            id.fqn(db),
            FqName::from_segments("kotlin.sequences", &["Sequence"])
        );
        assert!(
            !crate::type_decl(db, id).members(db).is_empty(),
            "stdlib Sequence should expose its members"
        );
    }
}

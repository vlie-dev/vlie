// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The stored form of an item tree: every record comes back as it was, and
//! bytes that are no item tree are refused.

use std::collections::BTreeSet;
use std::sync::Arc;

use proptest::prelude::*;
use rkyv::rancor::Error;
use vlie_core::{FileId, Language};
use vlie_item_tree::item_tree::{
    ArchivedItem, ArchivedItemTree, ArchivedMemberItem, ExplicitBackingField, Nullability,
};
use vlie_item_tree::{
    Annotation, AnnotationArgument, FileAstId, ImportItem, Item, ItemTree, MemberItem, Modifiers,
    Name, PackageName, PrimitiveType, TypeAliasItem, TypeRef, Visibility, WildcardBound,
    item_tree_of_text,
};

use super::type_ref::any_type_ref;
use super::{names, simple, tree_of};

const JAVA: &str = r#"
package p.q;
import java.util.List;
import java.util.*;
import static java.lang.Math.max;
import static java.lang.Math.*;
import module java.base;
@Deprecated(since = "9", forRemoval = true)
public abstract sealed class A<@N T extends Number & Comparable<T>> extends B<? super T>
        implements I, p.Out<String>.In<int[]> permits C {
    static final int[] xs = {1}, ys[] = {};
    @F(n = 0x1F, c = String.class, e = Level.ERROR, many = {"a", "b"}, in = @G(1)) @X String s;
    static { }
    { }
    protected <U extends T> A(U u, int... rest) throws java.io.IOException { }
    private native void f(final @X String @Y [] p);
    abstract List<?> g() throws E1, E2;
    enum E { ONE, @Deprecated TWO { void body() {} }; }
    record R<K>(@C K key, String... rest) { R { } }
    @interface Ann { int value() default 1; String[] names(); }
    interface Inner { default void d() {} }
    /** @deprecated gone */ int old;
}
"#;

const MODULE: &str = "open module m.n { requires transitive static java.sql; \
    exports p to a.b, c; opens q; uses p.S; provides p.S with p.T, p.U; }";

const KOTLIN: &str = r#"
@file:JvmName("Api")
package p.q
import a.b.C as D
import a.b.*
@Deprecated("x", level = DeprecationLevel.ERROR)
expect sealed class A<out T : Any, in U>(@param:P val a: Int = 1, private var b: String?, vararg c: Int)
    : I by other, Base<T>() where T : Comparable<T> {
    constructor() : this(1, null)
    init { }
    companion object { const val K = 1 }
    object Named
    inner class Deep { }
    enum class E(val n: Int) { ONE(1), TWO(2) { override fun f() {} }; open fun f() {} }
    data class Pair<X>(val x: X, val y: List<X?>)
    annotation class Ann(val kinds: Array<String> = [])
    fun interface Run { fun run() }
    typealias Local = Map<String, *>
    protected abstract suspend fun <reified R> String.g(f: suspend A.(Int) -> R, noinline h: () -> Unit): R & Any
    var w: @X List<out Number>
        @G inline get() = error("")
        private set(value) { }
    val cities: List<String>
        field: MutableList<String> = mutableListOf()
    val lazyValue by lazy { 1 }
    lateinit var late: p.Out<String>.In<Int>
}
context(c: Ctx) internal inline fun top(crossinline f: (Int) -> Int = { it }) = 1
val <T> List<T>.size2: Int get() = 2
actual typealias Alias<T> = List<T>
"#;

fn encode(tree: &ItemTree) -> Vec<u8> {
    rkyv::to_bytes::<Error>(tree)
        .expect("a tree encodes")
        .into_vec()
}

fn decode(bytes: &[u8]) -> Result<ItemTree, Error> {
    rkyv::from_bytes::<ItemTree, Error>(bytes)
}

fn assert_round_trip(tree: &ItemTree) {
    assert_eq!(&decode(&encode(tree)).expect("a stored tree decodes"), tree);
}

/// The kinds of record a tree holds, so a fixture that stops reaching one
/// fails. Each `match` is total, so a new kind has to be added here.
#[derive(Default)]
struct Kinds(BTreeSet<&'static str>);

impl Kinds {
    fn of(trees: &[ItemTree]) -> Self {
        let mut kinds = Self::default();
        for tree in trees {
            tree.imports.iter().for_each(|import| kinds.import(import));
            tree.items.iter().for_each(|item| kinds.item(item));
        }
        kinds
    }

    fn import(&mut self, import: &ImportItem) {
        self.0.insert(match import {
            ImportItem::Named { alias: None, .. } => "import",
            ImportItem::Named { alias: Some(_), .. } => "import as",
            ImportItem::Star { .. } => "import *",
            ImportItem::StaticNamed { .. } => "import static",
            ImportItem::StaticStar { .. } => "import static *",
            ImportItem::Module { .. } => "import module",
        });
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Class(class) => {
                self.0.insert("class");
                class.members.iter().for_each(|member| self.member(member));
                let supertypes = class.superclass.iter().chain(&class.interfaces);
                supertypes.for_each(|ty| self.ty(ty));
                let bounds = class.type_params.iter().flat_map(|param| &param.bounds);
                bounds.for_each(|ty| self.ty(ty));
            }
            Item::Function(function) => {
                self.0.insert("function");
                let params = function.params.iter().chain(&function.context_params);
                params.for_each(|param| self.ty(&param.type_ref));
            }
            Item::Property(_) => {
                self.0.insert("property");
            }
            Item::TypeAlias(_) => {
                self.0.insert("type alias");
            }
            Item::Module(_) => {
                self.0.insert("module");
            }
        }
    }

    fn member(&mut self, member: &MemberItem) {
        match member {
            MemberItem::Method(method) => {
                self.0.insert("member method");
                let types = method.params.iter().map(|param| &param.type_ref);
                let types = types.chain(&method.return_type).chain(&method.throws);
                types.for_each(|ty| self.ty(ty));
            }
            MemberItem::Field(field) => {
                self.0.insert("member field");
                self.ty(&field.type_ref);
            }
            MemberItem::Property(property) => {
                self.0.insert("member property");
                property.type_ref.iter().for_each(|ty| self.ty(ty));
            }
            MemberItem::Constructor(_) => {
                self.0.insert("member constructor");
            }
            MemberItem::EnumConstant(constant) => {
                self.0.insert("member enum constant");
                let members = constant.body_members.iter();
                members.for_each(|member| self.member(member));
            }
            MemberItem::Initializer(_) => {
                self.0.insert("member initializer");
            }
            MemberItem::Nested(class) => {
                self.0.insert("member class");
                self.item(&Item::Class(Arc::clone(class)));
            }
            MemberItem::TypeAlias(alias) => {
                self.0.insert("member type alias");
                self.ty(&alias.aliased_type);
            }
        }
    }

    fn ty(&mut self, ty: &TypeRef) {
        match ty {
            TypeRef::Named { type_args, .. } => {
                self.0.insert("type name");
                type_args.iter().for_each(|ty| self.ty(ty));
            }
            TypeRef::Array { element, .. } => {
                self.0.insert("type array");
                self.ty(element);
            }
            TypeRef::Primitive(_) => {
                self.0.insert("type primitive");
            }
            TypeRef::Function { .. } => {
                self.0.insert("type function");
            }
            TypeRef::Wildcard { bound } => {
                self.0.insert(match bound {
                    None => "type *",
                    Some((WildcardBound::Extends, _)) => "type out",
                    Some((WildcardBound::Super, _)) => "type in",
                });
            }
            TypeRef::DefinitelyNonNull(_) => {
                self.0.insert("type & Any");
            }
            TypeRef::Annotated { inner, .. } => {
                self.0.insert("type annotated");
                self.ty(inner);
            }
            TypeRef::Intersection(_) => {
                self.0.insert("type intersection");
            }
            TypeRef::TypeVariable { .. } => {
                self.0.insert("type variable");
            }
            TypeRef::Error => {
                self.0.insert("type error");
            }
        }
    }
}

/// A tree of source comes back from the store equal, whatever it declares.
#[test]
fn every_declaration_comes_back_from_its_stored_form() {
    let trees = [
        tree_of(JAVA, Language::Java),
        item_tree_of_text(
            "module-info.java",
            &super::parse("module-info.java", MODULE, Language::Java),
            Language::Java,
        ),
        tree_of(KOTLIN, Language::Kotlin),
        // Recovery leaves types and names out.
        tree_of("class { int; void f( }", Language::Java),
        tree_of("fun f(x: ) {}\nclass", Language::Kotlin),
        tree_of("", Language::Java),
    ];
    for tree in &trees {
        assert_round_trip(tree);
    }
    let expected = [
        "class",
        "function",
        "import",
        "import *",
        "import as",
        "import module",
        "import static",
        "import static *",
        "member class",
        "member constructor",
        "member enum constant",
        "member field",
        "member initializer",
        "member method",
        "member property",
        "member type alias",
        "module",
        "property",
        "type & Any",
        "type *",
        "type alias",
        "type annotated",
        "type array",
        "type error",
        "type function",
        "type in",
        "type intersection",
        "type name",
        "type out",
        "type primitive",
    ];
    let kinds: Vec<_> = Kinds::of(&trees).0.into_iter().collect();
    assert_eq!(kinds, expected);
}

/// A tree whose one alias stands for `aliased_type`.
fn alias_tree(aliased_type: TypeRef, annotations: Box<[Annotation]>) -> ItemTree {
    ItemTree {
        file: FileId::new(7),
        items: Box::new([Item::TypeAlias(TypeAliasItem {
            modifiers: Modifiers::EXPECT | Modifiers::PRIMARY,
            ast_id: FileAstId(u32::MAX),
            name: Name::new("Alias"),
            visibility: Visibility::Internal,
            type_params: Box::default(),
            aliased_type,
            annotations: annotations.clone(),
        })]),
        imports: Box::default(),
        package: Some(PackageName(names(&["p"]))),
        file_annotations: annotations,
    }
}

/// An annotation's values keep their kind: each of them is a field of its
/// own, and arrays and annotations nest.
#[test]
fn annotation_values_keep_their_kind_at_every_depth() {
    let empty = AnnotationArgument {
        name: None,
        class_literal: None,
        enum_constant: None,
        boolean: None,
        number: None,
        string_value: None,
        elements: None,
        annotation: None,
    };
    let values = [
        AnnotationArgument {
            name: Some(Name::new("value")),
            ..empty.clone()
        },
        AnnotationArgument {
            class_literal: Some(names(&["p", "C"])),
            ..empty.clone()
        },
        AnnotationArgument {
            enum_constant: Some(Name::new("ERROR")),
            ..empty.clone()
        },
        AnnotationArgument {
            boolean: Some(false),
            ..empty.clone()
        },
        AnnotationArgument {
            number: Some("0x1FL".into()),
            ..empty.clone()
        },
        AnnotationArgument {
            string_value: Some("a string past the inline capacity".into()),
            ..empty.clone()
        },
        AnnotationArgument {
            elements: Some(Box::default()),
            ..empty.clone()
        },
        empty.clone(),
    ];
    let annotation = |arguments: Box<[AnnotationArgument]>| Annotation {
        name: Name::new("A"),
        qualifier: Some(names(&["p"])),
        arguments,
        use_site: Some(Name::new("get")),
    };
    let nested = AnnotationArgument {
        elements: Some(Box::new([
            values[1].clone(),
            AnnotationArgument {
                annotation: Some(Box::new(annotation(values.clone().into()))),
                ..empty
            },
        ])),
        ..values[0].clone()
    };
    for arguments in [Box::default(), Box::from(values), Box::from([nested])] {
        let tree = alias_tree(TypeRef::Error, Box::new([annotation(arguments)]));
        assert_round_trip(&tree);
    }
}

/// The three states of nullability are told apart in the stored form of
/// every type that has one.
#[test]
fn nullability_is_stored_with_all_three_states() {
    for nullable in [
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    ] {
        for ty in [
            simple("A", nullable),
            TypeRef::Array {
                element: Box::new(TypeRef::Primitive(PrimitiveType::Int)),
                nullable,
            },
            TypeRef::TypeVariable {
                name: Name::new("T"),
                nullable,
            },
            TypeRef::Function {
                context: Box::default(),
                receiver: None,
                params: Box::default(),
                ret: Box::new(simple("R", Nullability::Nullable)),
                suspend: true,
                nullable,
            },
        ] {
            assert_round_trip(&alias_tree(ty, Box::default()));
        }
    }
}

/// An explicit field's two facts are stored apart from the property's.
#[test]
fn an_explicit_field_is_stored_with_its_own_type() {
    let tree = tree_of(
        "val a: List<Int>\n    field: MutableList<Int> = mutableListOf()",
        Language::Kotlin,
    );
    let Item::Property(property) = &decode(&encode(&tree)).unwrap().items[0] else {
        panic!("no property");
    };
    let Some(ExplicitBackingField {
        type_ref: Some(TypeRef::Named { name, .. }),
        has_initializer: true,
    }) = &property.explicit_field
    else {
        panic!("{:?}", property.explicit_field);
    };
    assert_eq!(name.as_str(), "MutableList");
}

/// A reader of the mapped bytes sees the same names and visibilities as one
/// that decodes them.
#[test]
fn a_stored_tree_is_read_in_place() {
    let text = "package p.q\nprivate fun a() {}\ninternal fun b() {}\nfun c() {}\n";
    let bytes = encode(&tree_of(text, Language::Kotlin));
    let stored = rkyv::access::<ArchivedItemTree, Error>(&bytes).unwrap();
    let package = stored.package.as_ref().unwrap();
    let segments: Vec<&str> = package.0.iter().map(|name| name.as_str()).collect();
    assert_eq!(segments, ["p", "q"]);
    let functions: Vec<_> = stored
        .items
        .iter()
        .map(|item| match item {
            ArchivedItem::Function(function) => {
                (function.name.as_str(), function.visibility.to_live())
            }
            _ => panic!("no function"),
        })
        .collect();
    assert_eq!(
        functions,
        [
            ("a", Visibility::Private),
            ("b", Visibility::Internal),
            ("c", Visibility::Public),
        ]
    );
    let java = "class C { protected int a; int b; }";
    let bytes = encode(&tree_of(java, Language::Java));
    let stored = rkyv::access::<ArchivedItemTree, Error>(&bytes).unwrap();
    let ArchivedItem::Class(class) = &stored.items[0] else {
        panic!("no class");
    };
    let visibilities: Vec<_> = class
        .members
        .iter()
        .map(|member| match member {
            ArchivedMemberItem::Field(field) => field.visibility.to_live(),
            _ => panic!("no field"),
        })
        .collect();
    assert_eq!(
        visibilities,
        [Visibility::Protected, Visibility::PackagePrivate]
    );
}

/// A store holds what another process wrote, so a cut or overwritten value
/// is refused and never read past its end.
#[test]
fn a_damaged_tree_is_refused() {
    let tree = tree_of(JAVA, Language::Java);
    let bytes = encode(&tree);
    for kept in (0..bytes.len()).step_by(61) {
        assert!(decode(&bytes[..kept]).is_err(), "{kept} bytes");
    }
    for value in [0x00, 0x7F, 0xFF] {
        assert!(decode(&vec![value; 256]).is_err(), "{value:#x}");
    }
    // The ids above the valid ones are reserved, and no file has one.
    let reserved = ItemTree {
        file: FileId::new(u32::MAX),
        ..tree_of("", Language::Java)
    };
    assert!(decode(&encode(&reserved)).is_err());
}

proptest! {
    #[test]
    fn any_type_comes_back_from_its_stored_form(ty in any_type_ref()) {
        let tree = alias_tree(ty, Box::default());
        prop_assert_eq!(decode(&encode(&tree)).unwrap(), tree);
    }

    /// Checking a value with one changed byte ends in an answer: an error,
    /// or a tree that stores and decodes again.
    #[test]
    fn a_changed_byte_never_breaks_the_reader(at in any::<prop::sample::Index>(), to in any::<u8>()) {
        let mut bytes = encode(&tree_of(KOTLIN, Language::Kotlin));
        let at = at.index(bytes.len());
        bytes[at] = to;
        if let Ok(tree) = decode(&bytes) {
            prop_assert_eq!(decode(&encode(&tree)).unwrap(), tree);
        }
    }
}

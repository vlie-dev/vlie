// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declarations of a Kotlin file facade in its document (SPC-0280).
//!
//! A facade's members are the document's top-level declarations, so no class
//! there holds them. A document rendered from the stub writes each as its
//! Kotlin declaration from metadata when available, as does a source archive.
//!
//! [`pairs`] matches the two sides one to one, so finding the declaration of
//! a member and the member of a declaration undo each other.

use vlie_binary_declarations::kotlin_model::{
    KotlinClassifier, KotlinMemberInfo, KotlinType, KotlinTypeParameter, KotlinTypeProjection,
    KotlinValueParameter, KotlinVariance,
};
use vlie_binary_declarations::{ClassStub, MemberKind, MemberStub};
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::{FileAstId, FunctionItem, Item, Modifiers, TypeRef, WildcardBound};
use vlie_salsa::Db;
use vlie_type_model::Nullability;

use super::render::rendered_kotlin_members;
use super::{LibraryDocument, Parsed, stub_of, type_in_archive};

/// A top-level declaration of a facade's stub.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Declared {
    /// The member at this index of the stub.
    Member(usize),
    /// The typealias at this index of the stub's metadata.
    TypeAlias(usize),
}

/// Whether `stub` holds the top-level declarations of a Kotlin file.
pub(super) fn is_facade(stub: &ClassStub) -> bool {
    stub.kotlin_info
        .as_ref()
        .is_some_and(|info| info.is_file_facade)
}

/// The ranges of the declaration of a facade's `declared` in the facade's
/// document, and of its name.
pub(super) fn locate(
    parsed: &Parsed,
    stub: &ClassStub,
    declared: Declared,
) -> Option<(rowan::TextRange, rowan::TextRange)> {
    let (_, ast_id) = pairs(parsed, stub)
        .into_iter()
        .find(|(found, _)| *found == declared)?;
    parsed.ranges(ast_id)
}

/// The members and typealiases of the facade whose document `document` is,
/// each with the top-level declaration that writes it. None for a class's
/// document, whose file can hold top-level declarations of another facade.
pub(super) fn symbols<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    document: &LibraryDocument,
    parsed: &Parsed,
) -> Vec<(FileAstId, DefKind<'db>)> {
    let (package, class) = document
        .binary_name
        .rsplit_once('/')
        .unwrap_or(("", &document.binary_name));
    let package = package.replace('/', ".");
    let facade = type_in_archive(db, jar_index, &package, &[class.into()]).and_then(|owner| {
        let stub = stub_of(db, jar_index, owner)?;
        is_facade(&stub).then_some((owner, stub))
    });
    let Some((owner, stub)) = facade else {
        return Vec::new();
    };
    pairs(parsed, &stub)
        .into_iter()
        .filter_map(|(declared, ast_id)| {
            let symbol = match declared {
                Declared::Member(index) => {
                    let id = MemberId::new(owner, u32::try_from(index).ok()?);
                    super::symbol_of(id, stub.members.get(index)?)
                }
                Declared::TypeAlias(index) => {
                    DefKind::TypeAlias(vlie_declaration_index::TypeAliasLoc::Library {
                        facade: owner,
                        index: u32::try_from(index).ok()?,
                    })
                }
            };
            Some((ast_id, symbol))
        })
        .collect()
}

/// Whether the source `parsed` declares something of the facade `stub`.
pub(super) fn is_declared_in(parsed: &Parsed, stub: &ClassStub) -> bool {
    !pairs(parsed, stub).is_empty()
}

/// What tells two declarations of one document apart before their types do:
/// the kind, the name and how many context parameters, receivers and value
/// parameters each has.
type Shape<'a> = (u8, &'a str, [usize; 3]);

/// A declaration on one side with its shape and what its types are.
struct Side<'a, Id, Types> {
    id: Id,
    shape: Shape<'a>,
    types: Types,
}

/// Each declaration of the facade `stub` with the declaration of `parsed`, the
/// facade's document, that writes it. None is in two pairs.
///
/// Of the declarations that share a shape, the two whose types agree in most
/// places are paired first. A source type can be an alias or need an import,
/// so types that don't agree don't exclude a pair, and what is left goes
/// together in order. The rendered document lists its members in the order of
/// the stub, which is all their order needs to say.
fn pairs(parsed: &Parsed, stub: &ClassStub) -> Vec<(Declared, FileAstId)> {
    let written: Vec<_> = parsed
        .tree
        .items
        .iter()
        .filter_map(|item| {
            let (id, shape) = match item {
                Item::Function(f) => {
                    let receivers = usize::from(f.receiver_type.is_some());
                    let counts = [f.context_params.len(), receivers, f.params.len()];
                    (f.ast_id, (0, f.name.as_str(), counts))
                }
                Item::Property(p) => {
                    let receivers = usize::from(p.receiver_type.is_some());
                    (
                        p.ast_id,
                        (1, p.name.as_str(), [p.context_params.len(), receivers, 0]),
                    )
                }
                Item::TypeAlias(a) => (a.ast_id, (2, a.name.as_str(), [0; 3])),
                _ => return None,
            };
            Some(Side {
                id,
                shape,
                types: item,
            })
        })
        .collect();
    let declared = if parsed.from_source {
        declared_in_source(stub)
    } else {
        declared_in_rendering(stub)
    };
    // The best score first, then the order of both sides.
    let mut matches: Vec<(std::cmp::Reverse<usize>, usize, usize)> = Vec::new();
    let mut by_shape: rustc_hash::FxHashMap<Shape<'_>, Vec<usize>> = Default::default();
    for (at, side) in written.iter().enumerate() {
        by_shape.entry(side.shape).or_default().push(at);
    }
    for (at, side) in declared.iter().enumerate() {
        for &other in by_shape.get(&side.shape).into_iter().flatten() {
            let score = side
                .types
                .map_or(0, |info| agreement(written[other].types, info));
            matches.push((std::cmp::Reverse(score), at, other));
        }
    }
    matches.sort_unstable();
    let mut taken = (vec![false; declared.len()], vec![false; written.len()]);
    let mut out = Vec::new();
    for (_, at, other) in matches {
        if !taken.0[at] && !taken.1[other] {
            taken.0[at] = true;
            taken.1[other] = true;
            out.push((declared[at].id, written[other].id));
        }
    }
    out
}

/// The declarations of `stub` as their Kotlin source writes them.
fn declared_in_source(stub: &ClassStub) -> Vec<Side<'_, Declared, Option<&KotlinMemberInfo>>> {
    let members = stub.members.iter().enumerate().filter_map(|(at, member)| {
        let info = member.kotlin_info.as_ref()?;
        let shape = match (info, &member.kind) {
            (KotlinMemberInfo::Function(f), MemberKind::Method { .. }) => {
                let receivers = usize::from(f.receiver.is_some());
                let context = f.context_parameters.len();
                let counts = [context, receivers, f.value_parameters.len()];
                (0, f.name.as_str(), counts)
            }
            (KotlinMemberInfo::Property(p), MemberKind::Property { .. }) => {
                let receivers = usize::from(p.receiver.is_some());
                (
                    1,
                    p.name.as_str(),
                    [p.context_parameters.len(), receivers, 0],
                )
            }
            _ => return None,
        };
        Some(Side {
            id: Declared::Member(at),
            shape,
            types: Some(info),
        })
    });
    members.chain(aliases(stub)).collect()
}

/// The declarations of `stub` as the document rendered from it writes them.
fn declared_in_rendering(stub: &ClassStub) -> Vec<Side<'_, Declared, Option<&KotlinMemberInfo>>> {
    let members = rendered_kotlin_members(stub).filter_map(|(at, member): (usize, &MemberStub)| {
        let info = member.kotlin_info.as_ref();
        let shape = match (info, &member.kind) {
            (Some(KotlinMemberInfo::Function(f)), MemberKind::Method { .. }) => (
                0,
                f.name.as_str(),
                [
                    f.context_parameters.len(),
                    usize::from(f.receiver.is_some()),
                    f.value_parameters.len(),
                ],
            ),
            (Some(KotlinMemberInfo::Property(p)), MemberKind::Property { .. }) => (
                1,
                p.name.as_str(),
                [
                    p.context_parameters.len(),
                    usize::from(p.receiver.is_some()),
                    0,
                ],
            ),
            (_, MemberKind::Method { .. }) => {
                let counts = [0, 0, member.signature.param_types.len()];
                (0, member.name.as_str(), counts)
            }
            (_, MemberKind::Property { .. }) => (1, member.name.as_str(), [0; 3]),
            _ => return None,
        };
        Some(Side {
            id: Declared::Member(at),
            shape,
            types: None,
        })
    });
    members.chain(aliases(stub)).collect()
}

fn aliases(
    stub: &ClassStub,
) -> impl Iterator<Item = Side<'_, Declared, Option<&KotlinMemberInfo>>> {
    let aliases = stub.kotlin_info.iter().flat_map(|info| &info.type_aliases);
    aliases.enumerate().map(|(at, alias)| Side {
        id: Declared::TypeAlias(at),
        shape: (2, alias.name.as_str(), [0; 3]),
        types: None,
    })
}

/// In how many places the types of the source declaration `written` are those
/// `declared` records: its receiver, its parameters, its result and the
/// bounds of its type parameters.
fn agreement(written: &Item, declared: &KotlinMemberInfo) -> usize {
    match (written, declared) {
        (Item::Function(w), KotlinMemberInfo::Function(d)) => {
            let parameters = |written: &[vlie_item_tree::ParamItem],
                              declared: &[KotlinValueParameter]| {
                (written.iter().zip(declared))
                    .filter(|(w, d)| {
                        let element = d.vararg_element_type.as_ref();
                        let vararg = w.modifiers.contains(Modifiers::VARARG);
                        vararg == element.is_some() && agrees(&w.type_ref, element.unwrap_or(&d.ty))
                    })
                    .count()
            };
            optional(w.receiver_type.as_ref(), d.receiver.as_ref())
                + parameters(&w.context_params, &d.context_parameters)
                + parameters(&w.params, &d.value_parameters)
                + result(w, &d.return_type)
                + bounds(&w.type_params, &d.type_parameters)
        }
        (Item::Property(w), KotlinMemberInfo::Property(d)) => {
            optional(w.receiver_type.as_ref(), d.receiver.as_ref())
                + optional(w.type_ref.as_ref(), Some(&d.return_type))
                + bounds(&w.type_params, &d.type_parameters)
        }
        _ => 0,
    }
}

fn optional(written: Option<&TypeRef>, declared: Option<&KotlinType>) -> usize {
    usize::from(matches!((written, declared), (Some(w), Some(d)) if agrees(w, d)))
}

/// A function without a result type and with a block body gives `Unit`.
fn result(written: &FunctionItem, declared: &KotlinType) -> usize {
    match &written.return_type {
        Some(ty) => usize::from(agrees(ty, declared)),
        None => usize::from(
            !written.has_expression_body && declared.class_name() == Some("kotlin.Unit"),
        ),
    }
}

fn bounds(written: &[vlie_item_tree::TypeParam], declared: &[KotlinTypeParameter]) -> usize {
    if written.len() != declared.len() {
        return 0;
    }
    let same = |(w, d): (&vlie_item_tree::TypeParam, &KotlinTypeParameter)| {
        w.bounds.len() == d.upper_bounds.len()
            && w.bounds
                .iter()
                .zip(&d.upper_bounds)
                .all(|(w, d)| agrees(w, d))
    };
    1 + (written.iter().zip(declared))
        .filter(|&pair| same(pair))
        .count()
}

/// Whether the source type `written` spells the metadata type `declared`, as
/// far as simple names tell: its class or the typealias it was written
/// through, its arguments and its nullability.
fn agrees(written: &TypeRef, declared: &KotlinType) -> bool {
    let written = written.unannotated();
    if let Some(alias) = &declared.abbreviation
        && agrees(written, alias)
    {
        return true;
    }
    match written {
        TypeRef::Named {
            name,
            type_args,
            nullable,
            ..
        } => {
            simple_name(declared) == Some(name.as_str())
                && (*nullable == Nullability::Nullable) == declared.nullable
                && type_args.len() == declared.arguments.len()
                && type_args
                    .iter()
                    .zip(&declared.arguments)
                    .all(|(w, d)| argument_agrees(w, d))
        }
        TypeRef::DefinitelyNonNull(inner) => {
            let name = match inner.unannotated() {
                TypeRef::Named { name, .. } => Some(name.as_str()),
                _ => None,
            };
            declared.definitely_non_null && simple_name(declared) == name
        }
        TypeRef::Function {
            receiver,
            params,
            ret,
            suspend,
            nullable,
            ..
        } => {
            let arguments = declared.function_arguments();
            let written: Vec<&TypeRef> = (receiver.iter().map(|r| &**r))
                .chain(params.iter())
                .chain([&**ret])
                .collect();
            declared.is_function_type()
                && *suspend == declared.suspend
                && receiver.is_some() == declared.is_extension_function_type()
                && (*nullable == Nullability::Nullable) == declared.nullable
                && written.len() == arguments.len()
                && written
                    .into_iter()
                    .zip(arguments)
                    .all(|(w, d)| argument_agrees(w, d))
        }
        _ => false,
    }
}

fn argument_agrees(written: &TypeRef, declared: &KotlinTypeProjection) -> bool {
    let (projection, inner) = match written.unannotated() {
        TypeRef::Wildcard { bound: None } => {
            return matches!(declared, KotlinTypeProjection::Star);
        }
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, inner)),
        } => (KotlinVariance::Out, &**inner),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, inner)),
        } => (KotlinVariance::In, &**inner),
        ty => (KotlinVariance::Invariant, ty),
    };
    matches!(declared, KotlinTypeProjection::Type { variance, ty }
        if *variance == projection && agrees(inner, ty))
}

/// The simple name of the class or type parameter `ty` names.
fn simple_name(ty: &KotlinType) -> Option<&str> {
    match &ty.classifier {
        KotlinClassifier::Class(name)
        | KotlinClassifier::TypeAlias(name)
        | KotlinClassifier::TypeParameter { name, .. } => name.rsplit(['.', '$']).next(),
        KotlinClassifier::Unresolved => None,
    }
}

#[cfg(test)]
mod tests {
    use vlie_core::Language;

    use super::super::render::render_kotlin;
    use super::*;

    const CALLABLES: &str = include_str!(
        "../../../../../tests/crates/vlie-binary-library-tests/tests/fixtures/kotlin-callables/Callables.kt"
    );
    const TOOLS: &str = include_str!(
        "../../../../../tests/crates/vlie-binary-library-tests/tests/fixtures/kotlin-renamed-facade/Tools.kt"
    );

    fn stub_in(jar: &str, class: &str) -> ClassStub {
        let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures")
            .join(jar);
        let mut reader = vlie_binary_archives::JarReader::from_path(&jar).unwrap();
        reader.read_class(&format!("{class}.class")).unwrap()
    }

    fn document(class: &str, text: &str, from_source: bool) -> LibraryDocument {
        LibraryDocument {
            archive: String::new(),
            binary_name: class.to_owned(),
            language: Language::Kotlin,
            text: text.into(),
            from_source,
        }
    }

    /// The line of `text` that declares what `range` spans, whole where the
    /// declaration is on one line.
    fn line(text: &str, range: rowan::TextRange) -> &str {
        text[range].lines().next().unwrap_or_default()
    }

    /// Each declaration of a facade is found under its Kotlin name in the
    /// facade's source and in a document rendered from the stub. The
    /// declaration found is that of no other member, so the member at it is
    /// the one looked for.
    #[test]
    fn every_facade_declaration_has_its_own_place_in_both_documents() {
        for (jar, class, source, expected) in [
            (
                "kotlin-callables.jar",
                "lib/calls/CallablesKt",
                CALLABLES,
                24,
            ),
            ("kotlin-renamed-facade.jar", "lib/tools/Tools", TOOLS, 16),
        ] {
            let stub = stub_in(jar, class);
            let source = document(class, source, true);
            let rendered = document(class, &render_kotlin(&stub, &[]), false);
            let found = |document: &LibraryDocument| pairs(&Parsed::of(document), &stub);
            for document in [&source, &rendered] {
                let found = found(document);
                let mut places: Vec<u32> = found.iter().map(|(_, id)| id.0).collect();
                places.sort_unstable();
                places.dedup();
                assert_eq!(places.len(), found.len(), "{class}");
            }
            for (at, member) in stub.members.iter().enumerate() {
                let name = match &member.kotlin_info {
                    Some(KotlinMemberInfo::Function(f)) => &f.name,
                    Some(KotlinMemberInfo::Property(p)) => &p.name,
                    _ => continue,
                };
                let at = Declared::Member(at);
                let (_, focus) =
                    locate(&Parsed::of(&source), &stub, at).expect("a declaration in source");
                assert_eq!(&source.text[focus], name.as_str());
                if member.visibility != vlie_binary_declarations::Visibility::Private {
                    let (_, focus) = locate(&Parsed::of(&rendered), &stub, at)
                        .unwrap_or_else(|| panic!("{name} is in {}", rendered.text));
                    assert_eq!(&rendered.text[focus], name.as_str());
                }
            }
            assert!(found(&source).len() >= expected, "{}", found(&source).len());
        }
    }

    /// Overloads that differ past their first parameter, in a type argument
    /// or in nullability are told apart, in both documents.
    #[test]
    fn an_overload_is_found_by_its_whole_signature() {
        let class = "lib/tools/Tools";
        let stub = stub_in("kotlin-renamed-facade.jar", class);
        let source = document(class, TOOLS, true);
        let rendered = document(class, &render_kotlin(&stub, &[]), false);
        for (descriptor, written, shown) in [
            (
                "(Ljava/lang/String;I)I",
                "fun pick(name: String, count: Int): Int = count",
                "fun pick(name: String, count: Int): Int",
            ),
            (
                "(Ljava/lang/String;Ljava/lang/String;)I",
                "fun pick(name: String, other: String): Int = 2",
                "fun pick(name: String, other: String): Int",
            ),
            (
                "(Ljava/lang/String;Ljava/util/List;)I",
                "fun pick(name: String, names: List<String>): Int = 3",
                "fun pick(name: String, names: List<String>): Int",
            ),
        ] {
            let named = |m: &MemberStub| m.name == "pick" && m.jvm_descriptor == descriptor;
            let at = Declared::Member(stub.members.iter().position(named).expect(descriptor));
            let (full, _) = locate(&Parsed::of(&source), &stub, at).unwrap();
            assert_eq!(line(&source.text, full), written);
            let (full, _) = locate(&Parsed::of(&rendered), &stub, at).unwrap();
            assert_eq!(line(&rendered.text, full), shown);
        }
        let numbers = stub.members.iter().position(|m| m.name == "pickNumbers");
        let at = Declared::Member(numbers.unwrap());
        let (full, _) = locate(&Parsed::of(&source), &stub, at).unwrap();
        assert!(source.text[full].contains("numbers: List<Int>"));
    }

    /// A typealias has a declaration in both documents, a function type in
    /// the rendered one as Kotlin writes it.
    #[test]
    fn a_typealias_is_located() {
        let class = "lib/tools/Tools";
        let stub = stub_in("kotlin-renamed-facade.jar", class);
        let rendered = document(class, &render_kotlin(&stub, &[]), false);
        let aliases = &stub.kotlin_info.as_ref().unwrap().type_aliases;
        for (name, shown) in [
            ("Row", "typealias Row = Map<String, Int>"),
            (
                "Later",
                "typealias Later<T> = suspend () -> suspend () -> T",
            ),
        ] {
            let at = aliases.iter().position(|a| a.name == name).unwrap();
            let (full, focus) =
                locate(&Parsed::of(&rendered), &stub, Declared::TypeAlias(at)).unwrap();
            assert_eq!(line(&rendered.text, full), shown);
            assert_eq!(&rendered.text[focus], name);
            let source = document(class, TOOLS, true);
            let (_, focus) = locate(&Parsed::of(&source), &stub, Declared::TypeAlias(at)).unwrap();
            assert_eq!(&TOOLS[focus], name);
        }
    }
}

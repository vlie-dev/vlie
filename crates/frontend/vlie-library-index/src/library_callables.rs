// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The top-level Kotlin declarations of an archive by name and by receiver
//! (SPC-0270): the functions, properties and typealiases its file facades
//! hold, and the erased receiver class of each extension.
//!
//! The table is part of the archive's
//! [`LibrarySymbolIndex`](crate::LibrarySymbolIndex) and is stored with it.
//! Each facade and each receiver class is written once and named by its
//! position, because one facade holds hundreds of declarations and a few
//! receivers carry most extensions.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use vlie_binary_declarations::class_stub::ClassStub;
use vlie_binary_declarations::kotlin_model::{
    KotlinClassifier, KotlinMemberInfo, KotlinType, KotlinVisibility,
};
use vlie_metadata_kotlin::kotlin_names::receiver_key;

/// The receiver key of an extension every value can take: one declared on
/// `Any`, and one on a type parameter, whose bound the caller checks.
pub const ANY_RECEIVER: &str = "kotlin.Any";

/// What a top-level Kotlin declaration is.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub enum LibraryCallableKind {
    /// A function.
    Function,
    /// A property.
    Property,
    /// A typealias.
    TypeAlias,
}

/// A class that holds top-level declarations.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
struct Facade {
    /// Its binary name, dotted.
    class: SmolStr,
    /// The Kotlin package of its declarations, which `@JvmPackageName` can
    /// make another than the class's own.
    package: SmolStr,
}

/// One stored declaration.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
struct Entry {
    /// The Kotlin name.
    name: SmolStr,
    /// The position of its facade.
    facade: u32,
    /// See [`LibraryCallable::kind`].
    kind: LibraryCallableKind,
    /// See [`LibraryCallable::index`].
    index: u32,
    /// The position of an extension's receiver class.
    receiver: Option<u32>,
    /// See [`LibraryCallable::internal`].
    internal: bool,
}

impl Entry {
    /// What the entries are sorted by, which no two share.
    fn order(&self) -> (&str, u32, LibraryCallableKind, u32) {
        (&self.name, self.facade, self.kind, self.index)
    }
}

/// The positions of the extensions among `entries`, by receiver and then
/// position.
fn extension_positions(entries: &[Entry]) -> Vec<u32> {
    let mut extensions: Vec<(u32, u32)> = (0u32..)
        .zip(entries)
        .filter_map(|(at, entry)| Some((entry.receiver?, at)))
        .collect();
    extensions.sort_unstable();
    extensions.into_iter().map(|(_, at)| at).collect()
}

/// The run of the sorted `rows` that `compare` finds equal.
fn equal_run<T>(rows: &[T], compare: impl Fn(&T) -> std::cmp::Ordering) -> &[T] {
    let start = rows.partition_point(|row| compare(row).is_lt());
    let rest = &rows[start..];
    &rest[..rest.partition_point(|row| compare(row).is_eq())]
}

/// One top-level Kotlin declaration of an archive.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LibraryCallable<'a> {
    /// The Kotlin name, whatever JVM name `@JvmName` gives it.
    pub name: &'a str,
    /// The Kotlin package an import names it through.
    pub package: &'a str,
    /// The binary name of the file facade or multi-file part that holds it.
    pub facade: &'a str,
    /// What it declares.
    pub kind: LibraryCallableKind,
    /// The index of a function or property among the facade's members, and
    /// of a typealias among the facade's typealiases.
    pub index: u32,
    /// The [`receiver_key`] of an extension's erased receiver class, and
    /// [`ANY_RECEIVER`] for a type parameter.
    pub receiver: Option<&'a str>,
    /// Whether it is `internal`, which only a friend of the archive's
    /// module reads. A `private` declaration is in no table.
    pub internal: bool,
}

/// The top-level Kotlin declarations of one archive.
#[derive(
    Clone,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct LibraryCallables {
    /// The classes that hold the declarations, by binary name.
    facades: Vec<Facade>,
    /// The receiver classes, sorted, each once.
    receivers: Vec<SmolStr>,
    /// The declarations, sorted by name, then facade, kind and index.
    entries: Vec<Entry>,
    /// The positions of the extensions in `entries`, sorted by receiver and
    /// then position.
    extensions: Vec<u32>,
}

impl std::fmt::Debug for LibraryCallables {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryCallables")
            .field("entries", &self.entries.len())
            .field("receivers", &self.receivers.len())
            .finish_non_exhaustive()
    }
}

impl LibraryCallables {
    /// The declarations named `name`, by facade and then in declaration
    /// order.
    pub fn named<'a>(&'a self, name: &str) -> impl Iterator<Item = LibraryCallable<'a>> + use<'a> {
        equal_run(&self.entries, |e| e.name.as_str().cmp(name))
            .iter()
            .filter_map(|entry| self.callable(entry))
    }

    /// The declarations of every package `keep` accepts, by name. This reads
    /// the whole table.
    pub fn in_packages<'a>(
        &'a self,
        keep: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = LibraryCallable<'a>> {
        self.entries
            .iter()
            .filter_map(|entry| self.callable(entry))
            .filter(move |found| keep(found.package))
    }

    /// The declarations that are no extension and whose name `keep` accepts,
    /// by name.
    pub fn without_receiver<'a, F>(
        &'a self,
        keep: F,
    ) -> impl Iterator<Item = LibraryCallable<'a>> + use<'a, F>
    where
        F: Fn(&str) -> bool,
    {
        self.entries
            .iter()
            .filter(move |entry| entry.receiver.is_none() && keep(&entry.name))
            .filter_map(|entry| self.callable(entry))
    }

    /// The extensions on the class whose [`receiver_key`] is `receiver`, by
    /// name: those named `name`, or all of them without one.
    pub fn extensions_on<'a>(
        &'a self,
        receiver: &str,
        name: Option<&str>,
    ) -> impl Iterator<Item = LibraryCallable<'a>> + use<'a> {
        let run = match self
            .receivers
            .binary_search_by(|r| r.as_str().cmp(receiver))
        {
            Ok(at) => {
                let of = |&position: &u32| self.entry(position).and_then(|e| e.receiver);
                equal_run(&self.extensions, |p| of(p).cmp(&Some(at as u32)))
            }
            Err(_) => &[],
        };
        // The entries are sorted by name, so the positions of a run are too.
        let run = match name {
            Some(name) => {
                let of = |&position: &u32| self.entry(position).map(|e| e.name.as_str());
                equal_run(run, |p| of(p).cmp(&Some(name)))
            }
            None => run,
        };
        run.iter()
            .filter_map(|&position| self.callable(self.entry(position)?))
    }

    /// Whether the archive declares nothing at the top level.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether a table read from the cache keeps what the searches rely on:
    /// every position names a row, the receivers and the entries are in
    /// order, and `extensions` lists each extension once, by receiver and
    /// then position, and no other entry.
    pub(crate) fn is_intact(&self) -> bool {
        let within = |position: u32, len: usize| (position as usize) < len;
        self.entries.iter().all(|entry| {
            within(entry.facade, self.facades.len())
                && entry
                    .receiver
                    .is_none_or(|r| within(r, self.receivers.len()))
        }) && self.receivers.is_sorted_by(|a, b| a < b)
            && self.entries.is_sorted_by(|a, b| a.order() < b.order())
            && self.extensions == extension_positions(&self.entries)
    }

    fn entry(&self, position: u32) -> Option<&Entry> {
        self.entries.get(position as usize)
    }

    fn callable<'a>(&'a self, entry: &'a Entry) -> Option<LibraryCallable<'a>> {
        let facade = self.facades.get(entry.facade as usize)?;
        let receiver = match entry.receiver {
            Some(at) => Some(self.receivers.get(at as usize)?.as_str()),
            None => None,
        };
        Some(LibraryCallable {
            name: &entry.name,
            package: &facade.package,
            facade: &facade.class,
            kind: entry.kind,
            index: entry.index,
            receiver,
            internal: entry.internal,
        })
    }
}

/// Collects the declarations of an archive's facades, in any order, into a
/// [`LibraryCallables`].
#[derive(Default)]
pub(crate) struct CallablesBuilder {
    facades: Vec<(Facade, Vec<Declared>)>,
}

struct Declared {
    name: SmolStr,
    kind: LibraryCallableKind,
    index: u32,
    receiver: Option<SmolStr>,
    internal: bool,
}

impl CallablesBuilder {
    /// Add what the class `binary` declares at the top level: nothing unless
    /// its metadata says it is a file facade, a multi-file part or a
    /// built-ins package. The facade of a multi-file class repeats its
    /// parts' JVM members without their metadata, so the parts alone count.
    pub(crate) fn add(&mut self, binary: &str, stub: &ClassStub) {
        let Some(info) = stub.kotlin_info.as_ref().filter(|i| i.is_file_facade) else {
            return;
        };
        let members = stub
            .members
            .iter()
            .enumerate()
            .filter_map(|(index, member)| {
                let index = u32::try_from(index).ok()?;
                let (name, kind, receiver, internal) = match member.kotlin_info.as_ref() {
                    Some(KotlinMemberInfo::Function(f)) => (
                        &f.name,
                        LibraryCallableKind::Function,
                        f.receiver.as_ref(),
                        is_internal(f.visibility)?,
                    ),
                    Some(KotlinMemberInfo::Property(p)) => (
                        &p.name,
                        LibraryCallableKind::Property,
                        p.receiver.as_ref(),
                        is_internal(p.visibility)?,
                    ),
                    None if stub.is_ambiguous_kotlin_function_member(index)
                        && matches!(
                            member.kind,
                            vlie_binary_declarations::MemberKind::Method {
                                is_static: true,
                                ..
                            }
                        ) =>
                    {
                        let internal = match member.visibility {
                            vlie_binary_declarations::Visibility::Public => false,
                            vlie_binary_declarations::Visibility::Internal => true,
                            _ => return None,
                        };
                        (&member.name, LibraryCallableKind::Function, None, internal)
                    }
                    _ => return None,
                };
                Some(Declared {
                    name: name.clone(),
                    kind,
                    index,
                    receiver: receiver.map(erased_receiver),
                    internal,
                })
            });
        let aliases = info
            .type_aliases
            .iter()
            .enumerate()
            .filter_map(|(index, alias)| {
                Some(Declared {
                    name: alias.name.clone(),
                    kind: LibraryCallableKind::TypeAlias,
                    index: u32::try_from(index).ok()?,
                    receiver: None,
                    internal: is_internal(alias.visibility)?,
                })
            });
        let declared: Vec<Declared> = members.chain(aliases).collect();
        if declared.is_empty() {
            return;
        }
        let package = info.package_name.clone().unwrap_or_else(|| {
            SmolStr::new(binary.rsplit_once('.').map_or("", |(package, _)| package))
        });
        let facade = Facade {
            class: SmolStr::new(binary),
            package,
        };
        self.facades.push((facade, declared));
    }

    pub(crate) fn finish(mut self) -> LibraryCallables {
        self.facades.sort_by(|(a, _), (b, _)| a.class.cmp(&b.class));
        let mut receivers: Vec<SmolStr> = self
            .facades
            .iter()
            .flat_map(|(_, declared)| declared)
            .filter_map(|d| d.receiver.clone())
            .collect();
        receivers.sort_unstable();
        receivers.dedup();
        let position: FxHashMap<&str, u32> = receivers
            .iter()
            .enumerate()
            .map(|(at, receiver)| (receiver.as_str(), at as u32))
            .collect();
        let mut facades = Vec::with_capacity(self.facades.len());
        let mut entries = Vec::new();
        for (at, (facade, declared)) in self.facades.into_iter().enumerate() {
            facades.push(facade);
            entries.extend(declared.into_iter().map(|d| Entry {
                receiver: d.receiver.and_then(|r| position.get(r.as_str()).copied()),
                name: d.name,
                facade: at as u32,
                kind: d.kind,
                index: d.index,
                internal: d.internal,
            }));
        }
        entries.sort_unstable_by(|a, b| a.order().cmp(&b.order()));
        let extensions = extension_positions(&entries);
        LibraryCallables {
            facades,
            receivers,
            entries,
            extensions,
        }
    }
}

/// Whether a declaration of this visibility is `internal`, or `None` for one
/// no other file reads.
fn is_internal(visibility: KotlinVisibility) -> Option<bool> {
    match visibility {
        KotlinVisibility::Public => Some(false),
        KotlinVisibility::Internal => Some(true),
        KotlinVisibility::Private
        | KotlinVisibility::PrivateToThis
        | KotlinVisibility::Protected
        | KotlinVisibility::Local => None,
    }
}

/// The receiver key of the receiver type `ty`: the [`receiver_key`] of its
/// class, whatever its arguments and nullability.
///
/// A type parameter, whatever its bound, and a type with no class of its own
/// have the key [`ANY_RECEIVER`], so a lookup never misses the extension.
/// kotlinc writes `suspend (A) -> B` for the JVM as the `Function2` it
/// compiles to, continuation included, marked `suspend`; its key is the
/// `kotlin.coroutines.SuspendFunction1` source sees.
fn erased_receiver(ty: &KotlinType) -> SmolStr {
    let KotlinClassifier::Class(name) = &ty.classifier else {
        return SmolStr::new_static(ANY_RECEIVER);
    };
    if ty.suspend
        && let Some(arity) = name
            .strip_prefix("kotlin.Function")
            .and_then(|arity| arity.parse::<u32>().ok())
            .and_then(|arity| arity.checked_sub(1))
    {
        return smol_str::format_smolstr!("kotlin.coroutines.SuspendFunction{arity}");
    }
    if name.contains('$') {
        receiver_key(&name.replace('$', "."))
    } else {
        receiver_key(name)
    }
}

/// A table with every kind of entry, for the test that pins the stored
/// layout.
#[cfg(test)]
pub(crate) fn sample() -> LibraryCallables {
    let entry = |name: &str, kind, receiver| Entry {
        name: name.into(),
        facade: 0,
        kind,
        index: 1,
        receiver,
        internal: false,
    };
    LibraryCallables {
        facades: vec![Facade {
            class: "jvm.FooKt".into(),
            package: "p".into(),
        }],
        receivers: vec![ANY_RECEIVER.into()],
        entries: vec![
            entry("a", LibraryCallableKind::Function, Some(0)),
            entry("b", LibraryCallableKind::Property, None),
            entry("c", LibraryCallableKind::TypeAlias, None),
        ],
        extensions: vec![0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_binary_declarations::class_stub::{KotlinClassInfo, MemberKind, MemberStub};
    use vlie_binary_declarations::kotlin_model::{
        JvmPropertySignature, KotlinMemberKind, KotlinModality, KotlinModifiers, KotlinProperty,
    };

    fn property(name: &str, receiver: Option<KotlinType>) -> MemberStub {
        MemberStub {
            name: name.into(),
            kind: MemberKind::Property {
                is_static: true,
                is_var: false,
                is_const: false,
                is_lateinit: false,
                getter: None,
                setter: None,
                backing_field: None,
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(KotlinProperty {
                name: name.into(),
                visibility: KotlinVisibility::Public,
                modality: KotlinModality::Final,
                member_kind: KotlinMemberKind::Declaration,
                modifiers: KotlinModifiers::default(),
                type_parameters: Vec::new(),
                receiver,
                context_receivers: Vec::new(),
                context_parameters: Vec::new(),
                return_type: KotlinType::class("kotlin.Int"),
                getter: None,
                getter_contract: None,
                setter: None,
                setter_parameter: None,
                jvm: JvmPropertySignature::default(),
                annotations: Vec::new(),
                hidden_api_since: None,
            }))),
            ..MemberStub::default()
        }
    }

    fn facade(fqn: &str, package: Option<&str>, members: Vec<MemberStub>) -> ClassStub {
        let mut stub = ClassStub::new(fqn.into());
        stub.members = members;
        stub.kotlin_info = Some(KotlinClassInfo {
            is_file_facade: true,
            package_name: package.map(SmolStr::new),
            ..KotlinClassInfo::default()
        });
        stub
    }

    fn built(stubs: &[ClassStub]) -> LibraryCallables {
        let mut builder = CallablesBuilder::default();
        for stub in stubs {
            builder.add(&stub.fqn, stub);
        }
        builder.finish()
    }

    /// Ambiguously reconciled facade functions remain in the package name
    /// index. JVM artifacts and private recovery candidates stay absent.
    #[test]
    fn ambiguous_facade_methods_stay_visible_in_index() {
        let method = |name: &str, visibility| MemberStub {
            name: name.into(),
            kind: MemberKind::Method {
                is_static: true,
                is_default: false,
                is_vararg: false,
            },
            visibility,
            ..MemberStub::default()
        };
        let mut stub = facade(
            "p.FKt",
            None,
            vec![
                method("call", vlie_binary_declarations::Visibility::Public),
                method("call", vlie_binary_declarations::Visibility::Public),
                method("forwarder", vlie_binary_declarations::Visibility::Public),
                method("private", vlie_binary_declarations::Visibility::Private),
            ],
        );
        stub.ambiguous_kotlin_function_members = vec![0, 1, 3];
        let table = built(&[stub]);
        assert_eq!(
            table
                .named("call")
                .map(|entry| entry.index)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
        assert_eq!(table.named("forwarder").count(), 0);
        assert_eq!(table.named("private").count(), 0);
    }

    /// The table is the same whatever order the archive lists its classes
    /// in, and a declaration's package is the one its metadata names.
    #[test]
    fn a_table_does_not_depend_on_class_order() {
        let string = || Some(KotlinType::class("kotlin.String"));
        let a = facade("p.AKt", None, vec![property("x", string())]);
        let b = facade("jvm.BKt", Some("q"), vec![property("x", string())]);
        let table = built(&[a.clone(), b.clone()]);
        assert_eq!(table, built(&[b, a]));
        let found: Vec<_> = table
            .named("x")
            .map(|c| (c.facade, c.package, c.receiver))
            .collect();
        assert_eq!(
            found,
            [
                ("jvm.BKt", "q", Some("kotlin.String")),
                ("p.AKt", "p", Some("kotlin.String")),
            ]
        );
        assert_eq!(table.extensions_on("kotlin.String", None).count(), 2);
        assert_eq!(table.extensions_on("kotlin.Strin", None).count(), 0);
        assert_eq!(table.named("").count(), 0);
    }

    /// A member of a class that is no facade is no top-level declaration.
    #[test]
    fn only_a_facade_contributes() {
        let mut class = facade("p.Box", None, vec![property("size", None)]);
        if let Some(info) = &mut class.kotlin_info {
            info.is_file_facade = false;
        }
        assert!(built(&[class]).is_empty());
    }

    /// An extension is found by its receiver and name under the Kotlin key of
    /// a JVM class its metadata names, and under no other spelling.
    #[test]
    fn a_mapped_jvm_receiver_is_filed_under_its_kotlin_key() {
        let on = |class: &str| Some(KotlinType::class(class));
        let table = built(&[facade(
            "p.AKt",
            None,
            vec![
                property("a", on("java.lang.Integer")),
                property("b", on("kotlin.Int")),
                property("c", on("java.util.Map$Entry")),
                property("d", on("kotlin.jvm.functions.Function1")),
            ],
        )]);
        let names = |receiver: &str, name| -> Vec<&str> {
            table
                .extensions_on(receiver, name)
                .map(|c| c.name)
                .collect()
        };
        assert_eq!(names("kotlin.Int", None), ["a", "b"]);
        assert_eq!(names("kotlin.Int", Some("b")), ["b"]);
        assert_eq!(names("kotlin.Int", Some("c")), [""; 0]);
        assert_eq!(names("java.lang.Integer", None), [""; 0]);
        assert_eq!(names("kotlin.collections.Map.Entry", None), ["c"]);
        assert_eq!(names("kotlin.Function1", None), ["d"]);
    }

    /// A stored table that a binary search could misread is not served: one
    /// whose positions point outside it, whose rows are out of order or
    /// repeated, or whose extension rows are not its extensions.
    #[test]
    fn a_malformed_table_is_not_intact() {
        let on = |class: &str| Some(KotlinType::class(class));
        let table = built(&[facade(
            "p.AKt",
            None,
            vec![
                property("x", on("kotlin.String")),
                property("y", on("kotlin.Int")),
                property("z", None),
            ],
        )]);
        assert!(table.is_intact());
        assert!(LibraryCallables::default().is_intact());
        assert!(sample().is_intact());
        for (what, tear) in [
            (
                "facades",
                (|t| t.facades.clear()) as fn(&mut LibraryCallables),
            ),
            ("receivers", |t| t.receivers.clear()),
            ("entries", |t| t.entries.clear()),
            ("receiver order", |t| t.receivers.reverse()),
            ("a repeated receiver", |t| {
                t.receivers[1] = t.receivers[0].clone();
            }),
            ("entry order", |t| t.entries.reverse()),
            ("extension order", |t| t.extensions.reverse()),
            ("a plain declaration", |t| t.extensions[1] = 2),
            ("a missing extension", |t| t.extensions.truncate(1)),
            ("a repeated extension", |t| {
                t.extensions[1] = t.extensions[0];
            }),
        ] {
            let mut torn = table.clone();
            tear(&mut torn);
            assert!(!torn.is_intact(), "{what}: {torn:?}");
        }
    }
}

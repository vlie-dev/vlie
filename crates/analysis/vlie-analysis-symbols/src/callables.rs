// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The top-level Kotlin declarations a file can refer to (SPC-0270): one
//! query over the workspace's tables and each classpath archive's, by name
//! or by the type of an extension's receiver.
//!
//! The two kinds of table are never merged. An archive's comes with its
//! symbol index and no edit reaches it, and a workspace module's follows
//! that module's declarations. This query reads both and keeps what the
//! asking file's compilation reads and may refer to.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_declaration_index::{ClassViewKey, SourceCallable, SourceTopLevel, TypeAliasLoc};
use vlie_hir_queries::MemberId;
use vlie_item_tree::Visibility;
use vlie_library_index::{ANY_RECEIVER, LibraryCallable, LibraryCallableKind, LibrarySymbolIndex};
use vlie_salsa::{Db, FileId, SourceFile, TypeId};
use vlie_type_model::{Type, TypeKind};

use crate::navigation::view_of;
use crate::reference_types::all_supertypes;

/// What [`kotlin_callables`] looks for.
#[derive(Copy, Clone, Debug)]
pub enum CallableLookup<'a, 'db> {
    /// The declarations of this name, in any package.
    Name(&'a str),
    /// The extensions whose receiver is the class of this type, one of its
    /// supertypes or `Any`, where every generic extension is. Whether the
    /// type also fits the receiver's type arguments, bounds and nullability
    /// is the caller's to check.
    Receiver(Type<'db>),
    /// Of the extensions [`Receiver`](Self::Receiver) finds, those of one
    /// name. No other extension on the receiver is read.
    Extension {
        /// The type of the value the extension is called on.
        receiver: Type<'db>,
        /// The declared name.
        name: &'a str,
    },
    /// The functions and properties of these packages.
    Packages(&'a FxHashSet<SmolStr>),
}

/// What a top-level Kotlin name declares.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CallableTarget<'db> {
    /// A function, a member of its file's facade class.
    Function(MemberId<'db>),
    /// A property, a member of its file's facade class.
    Property(MemberId<'db>),
    /// A typealias.
    TypeAlias(TypeAliasLoc<'db>),
}

/// A top-level Kotlin declaration that a file can refer to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KotlinCallable<'db> {
    /// The Kotlin name, whatever the JVM name.
    pub name: SmolStr,
    /// The Kotlin package, which an import names.
    pub package: SmolStr,
    /// Whether it declares an extension receiver.
    pub is_extension: bool,
    /// The declaration.
    pub target: CallableTarget<'db>,
}

/// The top-level Kotlin functions, properties and typealiases that `file`
/// can refer to and `lookup` finds. Those of the workspace come before those
/// of the classpath, whose archives come in the order the compilation searches
/// them. For a receiver this holds for each of its classes, the nearest first.
///
/// The file's compilation must read the declaration's file or archive, and
/// the declaration must be visible in `file`: a private one only in its own
/// file, an internal one only in its module and the module's friends. Both an
/// `expect` declaration and its `actual` are given where the file sees both.
/// A Java file refers to none, because it reads the facade classes instead.
pub fn kotlin_callables<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    lookup: CallableLookup<'_, 'db>,
) -> Vec<KotlinCallable<'db>> {
    if !file.language(db).is_kotlin() {
        return Vec::new();
    }
    let from = file.file_id(db);
    let view = view_of(db, file);
    let mut archives = Archives::of(db, view);
    let mut out = Vec::new();
    let (ty, name) = match lookup {
        CallableLookup::Name(name) => {
            for found in vlie_declaration_index::source_callables_named(db, name) {
                out.extend(source_callable(db, from, name, found));
            }
            archives.read(&mut out, |index| index.callables().named(name));
            return out;
        }
        CallableLookup::Packages(packages) => {
            let mut sorted: Vec<&SmolStr> = packages.iter().collect();
            sorted.sort_unstable();
            for package in sorted {
                for (name, member) in vlie_declaration_index::source_callables_in(db, package) {
                    let found = SourceCallable::Member(member);
                    out.extend(source_callable(db, from, name, found));
                }
            }
            archives.read(&mut out, |index| {
                index
                    .callables()
                    .in_packages(|package| packages.contains(package))
            });
            return out;
        }
        CallableLookup::Receiver(ty) => (ty, None),
        CallableLookup::Extension { receiver, name } => (receiver, Some(name)),
    };
    for receiver in receiver_keys(db, view, ty) {
        for (name, member) in vlie_declaration_index::source_extensions_on(db, &receiver, name) {
            let found = SourceCallable::Member(member);
            out.extend(source_callable(db, from, name, found));
        }
        archives.read(&mut out, |index| {
            index.callables().extensions_on(&receiver, name)
        });
    }
    out
}

/// The declarations [`kotlin_callables`] would find under any name `keep`
/// accepts, leaving out the extensions, which only a receiver reaches.
pub fn kotlin_top_levels<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    keep: &dyn Fn(&str) -> bool,
) -> Vec<KotlinCallable<'db>> {
    if !file.language(db).is_kotlin() {
        return Vec::new();
    }
    let from = file.file_id(db);
    let mut out: Vec<_> = vlie_declaration_index::source_callables_without_receiver(db, keep)
        .into_iter()
        .filter_map(|(name, found)| source_callable(db, from, name, found))
        .collect();
    Archives::of(db, view_of(db, file))
        .read(&mut out, |index| index.callables().without_receiver(keep));
    out
}

/// The declaration `found` as `from` refers to it, or `None` when `from`
/// can't.
fn source_callable<'db>(
    db: &'db dyn Db,
    from: FileId,
    name: &str,
    found: SourceCallable<'db>,
) -> Option<KotlinCallable<'db>> {
    let (file, visibility, package, is_extension, target) = match found {
        SourceCallable::Member(m) => {
            let SourceTopLevel {
                facade, item_index, ..
            } = m;
            let id = MemberId::new(facade, item_index);
            let target = if m.is_function {
                CallableTarget::Function(id)
            } else {
                CallableTarget::Property(id)
            };
            (m.file, m.visibility, m.package, m.is_extension, target)
        }
        SourceCallable::TypeAlias(a) => {
            let target = CallableTarget::TypeAlias(a.loc());
            (a.file, a.visibility, a.package, false, target)
        }
    };
    let visible = vlie_declaration_index::compilation_sees(db, from, file)
        && match visibility {
            Visibility::Private => vlie_salsa::same_declaring_file(db, from, file),
            Visibility::Internal => vlie_salsa::can_read_internal(db, from, file),
            _ => true,
        };
    visible.then(|| KotlinCallable {
        name: name.into(),
        package: package.text(db),
        is_extension,
        target,
    })
}

/// The classpath archives as one compilation reads them.
struct Archives<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    /// The index of each archive the compilation reads that can hold a
    /// top-level declaration, with the archive's place on the classpath, in
    /// the order the compilation searches them. Another compilation's archive
    /// is never opened.
    indexes: Vec<(u32, std::sync::Arc<LibrarySymbolIndex>)>,
    /// What each facade met so far is, by archive and binary name.
    facades: FxHashMap<(u32, SmolStr), Option<Facade<'db>>>,
}

/// A library facade the compilation reads.
#[derive(Copy, Clone)]
struct Facade<'db> {
    id: TypeId<'db>,
    /// Whether its archive is an output of a friend module, whose internal
    /// declarations the compilation may refer to.
    friend: bool,
}

impl<'db> Archives<'db> {
    fn of(db: &'db dyn Db, view: ClassViewKey<'db>) -> Self {
        let jars = db.classpath().map(|classpath| classpath.jars(db));
        let indexes = vlie_declaration_index::archives_in(db, view)
            .into_iter()
            .filter_map(|at| {
                let jar = jars.as_ref()?.get(at as usize)?;
                Some((
                    at,
                    vlie_library_index::jar_callable_index(db, jar.jar_id(db))?,
                ))
            })
            .collect();
        Self {
            db,
            view,
            indexes,
            facades: FxHashMap::default(),
        }
    }

    /// Add to `out` each declaration `find` gives in an archive, where the
    /// compilation reads that archive's copy of the facade.
    fn read<'a, I>(
        &'a mut self,
        out: &mut Vec<KotlinCallable<'db>>,
        find: impl Fn(&'a LibrarySymbolIndex) -> I,
    ) where
        I: Iterator<Item = LibraryCallable<'a>>,
    {
        let Self {
            db,
            view,
            indexes,
            facades,
        } = self;
        for (at, index) in indexes.iter() {
            for found in find(index) {
                let facade = *facades
                    .entry((*at, found.facade.into()))
                    .or_insert_with(|| library_facade(*db, *view, *at, found.facade));
                let Some(facade) = facade.filter(|f| f.friend || !found.internal) else {
                    continue;
                };
                let member = MemberId::new(facade.id, found.index);
                out.push(KotlinCallable {
                    name: found.name.into(),
                    package: found.package.into(),
                    is_extension: found.receiver.is_some(),
                    target: match found.kind {
                        LibraryCallableKind::Function => CallableTarget::Function(member),
                        LibraryCallableKind::Property => CallableTarget::Property(member),
                        LibraryCallableKind::TypeAlias => {
                            CallableTarget::TypeAlias(TypeAliasLoc::Library {
                                facade: facade.id,
                                index: found.index,
                            })
                        }
                    },
                });
            }
        }
    }
}

/// The facade with the binary name `class` in the archive at `archive`, or
/// `None` when `view` hides the archive or reads another one's copy.
fn library_facade<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    archive: u32,
    class: &str,
) -> Option<Facade<'db>> {
    let (package, name) = class.rsplit_once('.').unwrap_or(("", class));
    let id = vlie_declaration_index::classpath_type_id(db, package, name)?;
    let copy = vlie_declaration_index::class_copy_in(db, view, id)?;
    (copy.jar_index == archive).then(|| Facade {
        id,
        friend: vlie_declaration_index::is_friend_archive(db, view, id),
    })
}

/// The receiver keys an extension that takes a value of type `ty` can have,
/// each once: the type's own class, its supertypes and then `Any`. Empty for
/// a type inference couldn't tell.
fn receiver_keys<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> Vec<SmolStr> {
    let mut keys = ReceiverKeys {
        db,
        view,
        seen: FxHashSet::default(),
        keys: Vec::new(),
    };
    if matches!(ty.kind(db), TypeKind::Error) {
        return Vec::new();
    }
    keys.add_type(ty, 0);
    keys.keys.push(SmolStr::new_static(ANY_RECEIVER));
    keys.keys
}

/// How many bounds a type parameter's bounds are followed through, so one
/// that names itself ends.
const MAX_BOUND_DEPTH: usize = 8;

struct ReceiverKeys<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    seen: FxHashSet<SmolStr>,
    keys: Vec<SmolStr>,
}

impl<'db> ReceiverKeys<'db> {
    fn add(&mut self, key: SmolStr) {
        // `Any` comes last, whichever supertype names it first.
        if key != ANY_RECEIVER && self.seen.insert(key.clone()) {
            self.keys.push(key);
        }
    }

    /// Add `class`, then its supertypes, and at last the interfaces its JVM
    /// class alone has.
    fn add_class(&mut self, class: TypeId<'db>) {
        let mut classes = vec![class];
        classes.extend(all_supertypes(self.db, self.view, class));
        for &class in &classes {
            self.add_key(&vlie_declaration_index::class_source_name(self.db, class));
        }
        for &class in &classes {
            let interfaces =
                vlie_inference_bodies::undeclared_jvm_interfaces(self.db, self.view, class);
            for (package, name) in interfaces {
                if package.is_empty() {
                    self.add_key(name);
                } else {
                    self.add_key(&format!("{package}.{name}"));
                }
            }
        }
    }

    /// Add the key of the class `name`. A Java collection is a mutable Kotlin
    /// one, whose read-only supertype is its key.
    fn add_key(&mut self, name: &str) {
        if let Some(mutable) = vlie_metadata_kotlin::kotlin_inherited_name(name) {
            self.add(SmolStr::new_static(mutable));
        }
        self.add(vlie_metadata_kotlin::receiver_key(name));
    }

    /// Add the class `name` of the package `kotlin` and its supertypes, the
    /// class alone where the classpath has no standard library.
    fn add_builtin(&mut self, name: &str) {
        self.add(format_smolstr!("kotlin.{name}"));
        if let Some(class) =
            vlie_declaration_index::kotlin_builtin_type_id_in_view(self.db, self.view, name)
        {
            self.add_class(class);
        }
    }

    fn add_type(&mut self, root: Type<'db>, initial_depth: usize) {
        let db = self.db;
        let mut best_depth: FxHashMap<Type<'db>, usize> = FxHashMap::default();
        let mut stack = vec![(root, initial_depth)];
        while let Some((ty, depth)) = stack.pop() {
            if best_depth
                .get(&ty)
                .is_some_and(|&prev_depth| prev_depth <= depth)
            {
                continue;
            }
            best_depth.insert(ty, depth);
            match ty.capture_upper_bound(db).kind(db) {
                TypeKind::Applied { base, .. } => self.add_class(*base),
                TypeKind::Primitive(primitive) => self.add_builtin(primitive.kotlin_name()),
                TypeKind::IntegerLiteral(constant) => {
                    self.add_builtin(if constant.unsigned { "UInt" } else { "Int" });
                }
                TypeKind::Unit => self.add_builtin("Unit"),
                TypeKind::Array(element) => match element.kind(db) {
                    TypeKind::Primitive(primitive) => {
                        let name = primitive.kotlin_array_class_name();
                        self.add_builtin(name.strip_prefix("kotlin.").unwrap_or(name));
                    }
                    _ => self.add_builtin("Array"),
                },
                TypeKind::Function {
                    receiver,
                    params,
                    suspend,
                    ..
                } => {
                    let arity = params.len() + usize::from(receiver.is_some());
                    self.add(if *suspend {
                        format_smolstr!("kotlin.coroutines.SuspendFunction{arity}")
                    } else {
                        format_smolstr!("kotlin.Function{arity}")
                    });
                    self.add(SmolStr::new_static("kotlin.Function"));
                }
                TypeKind::TypeParam { owner, index } if depth < MAX_BOUND_DEPTH => {
                    let bounds = vlie_inference_bodies::declared_bounds_as_written(
                        db, self.view, *owner, *index,
                    );
                    for bound in bounds.into_iter().flatten().rev() {
                        stack.push((bound, depth + 1));
                    }
                }
                TypeKind::Intersection(parts) => {
                    for &part in parts.iter().rev() {
                        stack.push((part, depth));
                    }
                }
                TypeKind::Flexible { lower, upper } => {
                    stack.push((*upper, depth));
                    stack.push((*lower, depth));
                }
                TypeKind::TypeParam { .. }
                | TypeKind::Error
                | TypeKind::Never
                | TypeKind::InferVar { .. }
                | TypeKind::Captured { .. } => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;
    use vlie_type_model::Nullability;

    #[test]
    fn receiver_keys_revisits_type_param_at_shallower_depth() {
        let (mut db, file) =
            TestDb::single_kotlin("package p\ninterface Base\nclass Box<T : Base, A : T>\n");
        db.seal_workspace();
        let db_ref = db.db();
        let view = view_of(db_ref, file);
        let box_tid =
            vlie_declaration_index::resolve_type_id_from(db_ref, file.file_id(db_ref), "p", "Box")
                .expect("Box type");
        let t_param = Type::new(
            db_ref,
            TypeKind::TypeParam {
                owner: box_tid,
                index: 0,
            },
            Nullability::NotNull,
        );
        let a_param = Type::new(
            db_ref,
            TypeKind::TypeParam {
                owner: box_tid,
                index: 1,
            },
            Nullability::NotNull,
        );
        let intersection = Type::new(
            db_ref,
            TypeKind::Intersection(Box::new([a_param, t_param])),
            Nullability::NotNull,
        );
        // Convergent DAG in a single add_type call: A is popped first at
        // MAX_BOUND_DEPTH - 1 and pushes T at MAX_BOUND_DEPTH (where T's
        // bounds are not expanded); the intersection's own T then arrives at
        // MAX_BOUND_DEPTH - 1 and must still expand T's bound `p.Base`.
        let mut keys = ReceiverKeys {
            db: db_ref,
            view,
            seen: FxHashSet::default(),
            keys: Vec::new(),
        };
        keys.add_type(intersection, MAX_BOUND_DEPTH - 1);
        assert!(
            keys.keys.iter().any(|k| k == "p.Base"),
            "expected p.Base when T is revisited at shallower depth, got {:?}",
            keys.keys
        );
    }
}

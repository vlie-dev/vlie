// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The abstract method a class leaves without an implementation (JLS
//! 8.1.1.1, 8.4.8), as javac's `Types.firstUnimplementedAbstract` finds it,
//! for a named, local or anonymous class alike.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_item_tree::{ClassKind, Name, Visibility};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId, WellKnownType};
use vlie_type_model::{Type, TypeArg, TypeKind};

/// Hierarchy.
pub mod hierarchy;

pub use hierarchy::{InheritedMethod, InheritedMethodClosure, inherited_method_closure};
use hierarchy::{InheritedMethod as Method, Shape};

/// An abstract method a class inherits or declares and implements nowhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnimplementedAbstract<'db> {
    /// The class or interface that declares the method.
    pub owner: TypeId<'db>,
    /// The method's name.
    pub name: Name,
}

/// Index non-static methods by name once so per-method lookups avoid scanning
/// the whole closure.
fn instance_methods_by_name<'a, 'db>(
    methods: &'a [Method<'db>],
) -> FxHashMap<&'a Name, Vec<&'a Method<'db>>> {
    let mut by_name: FxHashMap<&'a Name, Vec<&'a Method<'db>>> = FxHashMap::default();
    for m in methods {
        if !m.is_static {
            by_name.entry(&m.name).or_default().push(m);
        }
    }
    by_name
}

/// The first abstract method `class` leaves unimplemented, in javac's order:
/// the class's own methods, then its superclass's closure, then each
/// interface's, each type's methods last declared first, and only in the
/// class itself, an abstract class or an interface. A method is implemented
/// by a concrete instance method of the same name whose parameters have the
/// same erasures as members of `class` (JLS 8.4.2), declared by a class of
/// the closure or as a default by an interface that is a subtype of the
/// abstract method's (JLS 8.4.8.4, 9.4.1.3), as javac's `implementation`
/// and `interfaceCandidates` find one.
///
/// `None` when every abstract method is implemented, and when a supertype
/// doesn't resolve or a signature can't be read, because the answer is then
/// unknown. A library class's methods are those of the copy the compilation
/// of `from` reads (ADR-0571).
pub fn first_unimplemented_abstract<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
) -> Option<UnimplementedAbstract<'db>> {
    let set = closure_members(db, from, class)?;
    let (closure, methods) = (&set.order, &set.methods);
    let by_name = instance_methods_by_name(methods);
    // The superclass chain, `class` first and `Object` last.
    let chain: Vec<TypeId<'db>> = closure
        .iter()
        .copied()
        .filter(|&t| !set.is_interface(t))
        .collect();
    // A generated implementation belongs to the class that delegates it,
    // including a superclass inherited from Kotlin or Lombok (REQ-1495).
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let generated: Vec<_> = chain
        .iter()
        .map(|&owner| {
            (
                owner,
                crate::super_members::delegated_interfaces(db, view, owner),
                crate::delegates::delegated_methods(db, from, owner),
            )
        })
        .collect();
    // `d` overrides `m` when their parameters have the same erasures as
    // members of `class`, or as members of `d`'s own class, which may reach
    // `m`'s with arguments a raw `class` erases (JLS 8.4.8.1): a raw
    // subclass of `Enum` still inherits `compareTo` implemented.
    let overrides = |d: &Method<'db>, m: &Method<'db>, erasures: &[String]| {
        if std::ptr::eq(d, m) || d.name != m.name || d.is_static {
            return false;
        }
        if d.owner == m.owner {
            if d.erasures.as_deref().is_some_and(|e| e != erasures) {
                return false;
            }
            // Substitution can make sibling overloads override-equivalent,
            // but equal erasures alone do not prove a subsignature (JLS 8.4.2).
            if let Some(file) = db.lookup_file(from) {
                let fim = vlie_name_resolution::file_import_map(db, file);
                let read = |method: &Method<'db>| {
                    vlie_type_relations::member_parameters::member_parameters(
                        db,
                        &fim,
                        class,
                        method.owner,
                        method.index,
                    )
                };
                if let (Some(a), Some(b)) = (read(d), read(m)) {
                    return a.subsignature(db, class, &b).unwrap_or(true);
                }
            }
            return d.erasures.as_deref().is_none_or(|e| e == erasures);
        }
        let as_declared = || {
            let own = vlie_type_relations::member_parameters::erased_parameter_names(
                db, view, d.owner, d.owner, d.index,
            );
            let overridden = vlie_type_relations::member_parameters::erased_parameter_names(
                db, view, d.owner, m.owner, m.index,
            );
            matches!((own, overridden), (Some(a), Some(b)) if a == b)
        };
        d.erasures.as_deref().is_none_or(|e| e == erasures) || as_declared()
    };
    // javac searches the class, and an abstract class or interface it
    // reaches through others of those kinds alone: a concrete superclass is
    // taken as complete, and nothing above it is searched
    // (`firstUnimplementedAbstractImpl`).
    let searched: FxHashSet<TypeId<'db>> = {
        let mut searched = FxHashSet::default();
        let mut stack = vec![class];
        while let Some(t) = stack.pop() {
            let open = t == class
                || matches!(
                    set.shape_of(t),
                    Some(Shape::Interface | Shape::AbstractClass)
                );
            if open && searched.insert(t) {
                stack.extend_from_slice(set.direct(t));
            }
        }
        searched
    };
    for m in methods.iter().filter(|m| m.is_abstract && !m.is_static) {
        if !searched.contains(&m.owner) || implicitly_implemented(db, class, m) {
            continue;
        }
        let Some(erasures) = &m.erasures else {
            continue;
        };
        let candidates = by_name.get(&m.name).map_or(&[][..], Vec::as_slice);
        // javac's `implementation`: the first method of the superclass
        // chain, lowest first, that overrides `m`, abstract or not; `m`
        // itself when its own class comes first.
        let in_class = generated.iter().find_map(|(c, interfaces, delegated)| {
            let c = *c;
            let implemented = candidates.iter().any(|&d| {
                d.owner == c && (c != m.owner || !d.is_abstract) && overrides(d, m, erasures)
            });
            // Substitution can make a concrete sibling overload implement
            // the abstract declaration in this instantiation (JLS 8.4.8).
            if implemented
                || interfaces
                    .iter()
                    .any(|&interface| set.reaches(interface, m.owner))
                || delegated
                    .iter()
                    .any(|d| d.name == m.name && d.erasures[..] == erasures[..])
            {
                Some(true)
            } else if c == m.owner {
                Some(false)
            } else {
                None
            }
        });
        // javac's `interfaceCandidates`: a method of an interface that is a
        // subtype of `m`'s owner, a default or one that redeclares `m`.
        let implemented = in_class == Some(true)
            || candidates.iter().any(|&d| {
                set.is_interface(d.owner)
                    && d.owner != m.owner
                    && set.reaches(d.owner, m.owner)
                    && overrides(d, m, erasures)
            });
        if !implemented {
            return Some(UnimplementedAbstract {
                owner: m.owner,
                name: m.name.clone(),
            });
        }
    }
    None
}
/// Closure members.
pub fn closure_members<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
) -> Option<std::sync::Arc<InheritedMethodClosure<'db>>> {
    let set = inherited_method_closure(db, vlie_declaration_index::ClassViewKey::of_file(db, from), class);
    set.complete.then_some(set)
}

/// The methods javac's `Check.checkOverride` reads for a deprecated
/// override of the instance method at member `index` of `class`: the
/// implementation `class`'s superclass chain gives the method, and each
/// interface method it overrides that `class` implements directly or that
/// no superclass implements (`isDeprecatedOverrideIgnorable`). A method
/// overrides another of its name whose parameters have the same erasures
/// as members of `class` (JLS 8.4.8.1). Empty when the closure can't be
/// read. A library class's methods are those of the copy the compilation of
/// `from` reads (ADR-0571). Each of `class`'s own instance methods is
/// answered with its member index, from one read of the closure.
pub fn deprecation_checked_overrides<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
) -> FxHashMap<u32, Vec<(TypeId<'db>, u32)>> {
    let mut all = FxHashMap::default();
    let Some(set) = closure_members(db, from, class) else {
        return all;
    };
    let (closure, methods) = (&set.order, &set.methods);
    let by_name = instance_methods_by_name(methods);
    let direct = set.direct(class);
    let superclasses: Vec<TypeId<'db>> = closure
        .iter()
        .copied()
        .filter(|&t| t != class && !set.is_interface(t))
        .collect();
    for m in methods.iter().filter(|m| m.owner == class && !m.is_static) {
        let Some(erasures) = &m.erasures else {
            continue;
        };
        let candidates = by_name.get(&m.name).map_or(&[][..], Vec::as_slice);
        let overrides = |d: &Method<'db>| {
            d.owner != class
                && d.visibility != Visibility::Private
                && d.erasures.as_deref() == Some(&erasures[..])
        };
        let mut out = Vec::new();
        let implementation = superclasses.iter().find_map(|&c| {
            candidates
                .iter()
                .copied()
                .find(|&d| d.owner == c && overrides(d))
        });
        if let Some(d) = implementation {
            out.push((d.owner, d.index));
        }
        for d in candidates
            .iter()
            .copied()
            .filter(|&d| set.is_interface(d.owner) && overrides(d))
        {
            if direct.contains(&d.owner) || implementation.is_none() {
                out.push((d.owner, d.index));
            }
        }
        all.insert(m.index, out);
    }
    all
}

/// The methods each instance method of `class` overrides (JLS 8.4.8.1):
/// every method of its closure of the same name whose parameters have the
/// same erasures as members of `class`, which `class` would inherit, keyed
/// by the overriding method's member index in `class`. A method is left out
/// when its own parameters, or those of a supertype method of its name,
/// can't be read, because whether it overrides is then unknown; `None` when
/// the closure can't be read. A library class's methods are those of the
/// copy the compilation of `from` reads (ADR-0571).
pub fn overridden_methods<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
) -> Option<FxHashMap<u32, Vec<(TypeId<'db>, u32)>>> {
    let set = closure_members(db, from, class)?;
    let methods = &set.methods;
    let by_name = instance_methods_by_name(methods);
    let mut all = FxHashMap::default();
    for m in methods.iter().filter(|m| m.owner == class && !m.is_static) {
        let Some(erasures) = &m.erasures else {
            continue;
        };
        let candidates = by_name.get(&m.name).map_or(&[][..], Vec::as_slice);
        let mut overridden = Vec::new();
        let mut unknown = false;
        for &d in candidates {
            if d.owner == class {
                continue;
            }
            let Some(d_erasures) = d.erasures.as_deref() else {
                unknown = true;
                break;
            };
            if d_erasures == &erasures[..] {
                overridden.push((d.owner, d.index));
            }
        }
        if !unknown {
            all.insert(m.index, overridden);
        }
    }
    Some(all)
}

/// A method a class inherits that implements an abstract method of an
/// interface the class names directly, as javac's
/// `Check.checkImplementations` pairs them for `checkOverride`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct InheritedImplementation<'db> {
    /// The class of the superclass chain that declares the implementation.
    pub owner: TypeId<'db>,
    /// The implementation's member index in `owner`.
    pub index: u32,
    /// The interface that declares the abstract method.
    pub abstract_owner: TypeId<'db>,
    /// The abstract method's member index in `abstract_owner`.
    pub abstract_index: u32,
}

/// The abstract interface methods of class `class`, of the interfaces it
/// names in its `implements` clause, that a superclass implements: javac's
/// `Check.checkImplementations` finds each abstract method's implementation
/// in the class's superclass chain (`MethodSymbol.implementation`) and runs
/// `checkOverride` on one the class inherits, whose deprecation check
/// `isDeprecatedOverrideIgnorable` passes over unless the class implements
/// the interface directly. A method implements another of its name whose
/// parameters have the same erasures as members of `class` (JLS 8.4.8.1).
/// Empty for an interface, and when the closure can't be read.
pub fn inherited_interface_implementations<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
) -> Vec<InheritedImplementation<'db>> {
    let Some(set) = closure_members(db, from, class) else {
        return Vec::new();
    };
    let (closure, methods) = (&set.order, &set.methods);
    if set.is_interface(class) {
        return Vec::new();
    }
    let by_name = instance_methods_by_name(methods);
    let direct = set.direct(class);
    // The superclass chain, `class` first and `Object` last.
    let chain: Vec<TypeId<'db>> = closure
        .iter()
        .copied()
        .filter(|&t| !set.is_interface(t))
        .collect();
    let mut out = Vec::new();
    for m in methods.iter().filter(|m| {
        m.is_abstract && !m.is_static && set.is_interface(m.owner) && direct.contains(&m.owner)
    }) {
        let Some(erasures) = &m.erasures else {
            continue;
        };
        let candidates = by_name.get(&m.name).map_or(&[][..], Vec::as_slice);
        let implementation = chain.iter().find_map(|&c| {
            candidates.iter().copied().find(|&d| {
                d.owner == c
                    && d.visibility != Visibility::Private
                    && d.erasures.as_deref() == Some(&erasures[..])
            })
        });
        if let Some(d) = implementation
            && d.owner != class
        {
            out.push(InheritedImplementation {
                owner: d.owner,
                index: d.index,
                abstract_owner: m.owner,
                abstract_index: m.index,
            });
        }
    }
    out
}

/// A method's name and its parameter erasures, read as members of a class.
type Signature<'a> = (&'a Name, &'a [String]);

/// A method's parameter erasures.
type Erasures = Box<[String]>;

/// Why a class inherits one method signature from interfaces in conflict.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InheritedConflictReason {
    /// Defaults from two interfaces, neither a subtype of the other.
    UnrelatedDefaults,
    /// A default from one interface and an abstract method from another,
    /// inherited by an interface or an abstract class.
    DefaultAndAbstract,
    /// Abstract methods whose return types neither of which can stand for
    /// the other, inherited by an interface or an abstract class.
    IncompatibleReturns,
}

impl InheritedConflictReason {
    /// The code that reports it.
    pub fn kind(self) -> vlie_diagnostics::DiagnosticKind {
        match self {
            Self::UnrelatedDefaults => vlie_diagnostics::DiagnosticKind::InheritsUnrelatedDefaults,
            Self::DefaultAndAbstract => {
                vlie_diagnostics::DiagnosticKind::InheritsDefaultAndAbstract
            }
            Self::IncompatibleReturns => {
                vlie_diagnostics::DiagnosticKind::InheritsIncompatibleReturns
            }
        }
    }
}

/// A method signature a class inherits from interfaces in conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InheritedConflict {
    /// The method's name.
    pub name: Name,
    /// Why the inherited methods conflict.
    pub reason: InheritedConflictReason,
}

/// The instance method signatures `class` inherits only from interfaces,
/// through two or more methods none of whose interfaces is a proper subtype
/// of another's (`Types.prune`), so two of one generic interface that its
/// type arguments make coincide count as two, without declaring the
/// signature itself, where javac reports the interfaces as
/// incompatible (JLS 8.4.8.4, 9.4.1.3; `Check.checkDefaultMethodClashes`
/// and `Check.checkCompatibleAbstracts`): defaults from two of them, or, in
/// an interface or an abstract class, a default and an abstract method, or
/// abstract methods of different interfaces whose return types neither of
/// which can stand for the other (one interface's are
/// [`parameterized_collisions`]'). A method of a class in the closure,
/// `Object`'s included, is inherited over every interface's of its signature and settles it.
///
/// Signatures are the parameter erasures read as members of `class`, ordered
/// by name and then erasures. Empty when a supertype doesn't resolve. A
/// library class's methods are those of the copy the compilation of `from`
/// reads (ADR-0571).
pub fn inherited_interface_conflicts<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
) -> Vec<InheritedConflict> {
    let Some(set) = closure_members(db, from, class) else {
        return Vec::new();
    };
    let methods = &set.methods;
    let Some(source) = db.lookup_file(from) else {
        return Vec::new();
    };
    let fim = vlie_name_resolution::file_import_map(db, source);
    let may_stay_abstract = set.shape_of(class) != Some(Shape::Class);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let own: FxHashSet<(&Name, &[String])> = methods
        .iter()
        .filter(|m| m.owner == class)
        .filter_map(|m| Some((&m.name, m.erasures.as_deref()?)))
        .collect();
    let inherited = methods
        .iter()
        .filter(|m| {
            m.owner != class
                && !m
                    .erasures
                    .as_deref()
                    .is_some_and(|erasures| own.contains(&(&m.name, erasures)))
        })
        .map(|m| (0usize, m));
    interface_conflicts(
        inherited,
        &|t| set.is_interface(t),
        &|a, b| set.reaches(a, b),
        &|(_, a), (_, b)| same_declaration(db, view, a, b),
        may_stay_abstract,
        &|(_, a), (_, b)| {
            vlie_type_relations::member_parameters::inherited_returns_compatible(
                db,
                &fim,
                class,
                (a.owner, a.index),
                (b.owner, b.index),
            )
        },
    )
}

/// The first conflict of the methods the intersection of `parts` inherits,
/// which javac reports where the intersection is written: it attributes a
/// cast's and a type parameter's intersection as an abstract class that
/// extends and implements its components (`Attr.checkIntersection`). Two
/// return types are compared before a default is looked for.
///
/// `None` when a component isn't a class or its supertypes don't resolve. A
/// method that depends on a type argument which is a wildcard or can't be
/// read is left out.
pub fn intersection_conflict<'db>(
    db: &'db dyn Db,
    from: FileId,
    parts: &[Type<'db>],
) -> Option<InheritedConflict> {
    let fim = vlie_name_resolution::file_import_map(db, db.lookup_file(from)?);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let mut sets = Vec::with_capacity(parts.len());
    for part in parts {
        let TypeKind::Applied { base, args, .. } = part.kind(db) else {
            return None;
        };
        let error = Type::new_error(db);
        let args: Vec<Type<'db>> = args
            .iter()
            .map(|arg| match arg {
                TypeArg::Invariant(t) => *t,
                _ => error,
            })
            .collect();
        sets.push((*base, args, closure_members(db, from, *base)?));
    }
    // `ty`, which a member of the component `base` names, with the arguments
    // the intersection gives the component.
    let substituted = |base: TypeId<'db>, args: &[Type<'db>], ty: Type<'db>| {
        let error = Type::new_error(db);
        vlie_type_hierarchy::type_resolve::substitute_owner_type_params(
            db,
            base,
            ty,
            args,
            Some(error),
        )
    };
    let mut reaches: FxHashMap<(usize, TypeId<'db>), Option<Option<Vec<Type<'db>>>>> =
        FxHashMap::default();
    for (set_idx, (base, args, set)) in sets.iter().enumerate() {
        for &owner in &set.order {
            let reach = vlie_type_relations::override_return::owner_reach(db, view, *base, owner).map(
                |reach| {
                    reach.map(|types| {
                        types
                            .into_iter()
                            .map(|t| substituted(*base, args, t))
                            .collect()
                    })
                },
            );
            reaches.insert((set_idx, owner), reach);
        }
    }
    let returned = |(set_idx, m): (usize, &Method<'db>)| {
        let (base, args, _) = &sets[set_idx];
        let ret =
            vlie_type_relations::member_parameters::declared_return(db, &fim, *base, m.owner, m.index)?;
        let ret = substituted(*base, args, ret);
        (!ret.has_error(db)).then_some(ret)
    };
    let methods: Vec<(usize, Method<'db>)> = sets
        .iter()
        .enumerate()
        .flat_map(|(set_idx, (_, args, set))| set.methods.iter().map(move |m| (set_idx, args, m)))
        .map(|(set_idx, args, m)| {
            let mut method = m.clone();
            if !args.is_empty() && m.erasures.as_deref().is_some_and(|e| !e.is_empty()) {
                method.erasures = reaches
                    .get(&(set_idx, m.owner))
                    .and_then(|reach| reach.as_ref())
                    .and_then(|reach| {
                        vlie_type_relations::member_parameters::erased_parameter_names_given(
                            db,
                            view,
                            m.owner,
                            m.index,
                            reach.as_deref(),
                        )
                    });
            }
            (set_idx, method)
        })
        .collect();
    let same_reach = |idx_a: usize, owner_a: TypeId<'db>, idx_b: usize, owner_b: TypeId<'db>| match (
        reaches.get(&(idx_a, owner_a)),
        reaches.get(&(idx_b, owner_b)),
    ) {
        (Some(Some(Some(a))), Some(Some(Some(b)))) => {
            a.len() == b.len()
                && a.iter().zip(b.iter()).all(|(x, y)| {
                    x.with_nullability_stripped(db) == y.with_nullability_stripped(db)
                })
        }
        (a, b) => a == b,
    };
    let conflicts = interface_conflicts(
        methods.iter().map(|(set_idx, m)| (*set_idx, m)),
        &|t| sets.iter().any(|(_, _, set)| set.is_interface(t)),
        &|a, b| sets.iter().any(|(_, _, set)| set.reaches(a, b)),
        &|(idx_a, a), (idx_b, b)| {
            same_declaration(db, view, a, b)
                && (idx_a == idx_b || same_reach(idx_a, a.owner, idx_b, b.owner))
        },
        true,
        &|a, b| {
            vlie_type_relations::member_parameters::returns_compatible(
                db,
                view,
                returned(a)?,
                returned(b)?,
            )
        },
    );
    let returns = |c: &InheritedConflict| c.reason == InheritedConflictReason::IncompatibleReturns;
    conflicts
        .iter()
        .find(|c| returns(c))
        .or(conflicts.first())
        .cloned()
}

/// Whether two inherited methods are one declaration: one interface reached
/// by two paths lists a method once, and two of its methods count apart when
/// they are declared with different signatures.
fn same_declaration<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    a: &Method<'db>,
    b: &Method<'db>,
) -> bool {
    let as_declared = |m: &Method<'db>| {
        vlie_type_relations::member_parameters::erased_parameter_names(
            db, view, m.owner, m.owner, m.index,
        )
    };
    a.owner == b.owner && (a.index == b.index || as_declared(a) == as_declared(b))
}

/// The conflicts among `methods`, which one type inherits: its signatures by
/// name and then parameter erasures. Each method carries its originating
/// component tag (`0` for a single class closure, or the component index for
/// an intersection). `overrides` tells whether the first type is a subtype
/// of the second, `same_declaration` whether two methods count as one
/// ([`same_declaration`]), and `returns_compatible` whether the return type
/// of one method can stand for the other's.
type MethodPairPred<'f, 'db> = dyn Fn((usize, &Method<'db>), (usize, &Method<'db>)) -> bool + 'f;
type MethodPairCompat<'f, 'db> =
    dyn Fn((usize, &Method<'db>), (usize, &Method<'db>)) -> Option<bool> + 'f;

fn interface_conflicts<'a, 'db: 'a>(
    methods: impl Iterator<Item = (usize, &'a Method<'db>)>,
    is_interface: &dyn Fn(TypeId<'db>) -> bool,
    overrides: &dyn Fn(TypeId<'db>, TypeId<'db>) -> bool,
    same_declaration: &MethodPairPred<'_, 'db>,
    may_stay_abstract: bool,
    returns_compatible: &MethodPairCompat<'_, 'db>,
) -> Vec<InheritedConflict> {
    let mut by_sig: FxHashMap<Signature<'a>, Vec<(usize, &'a Method<'db>)>> = FxHashMap::default();
    for (tag, m) in methods.filter(|(_, m)| !m.is_static) {
        let Some(erasures) = m.erasures.as_deref() else {
            continue;
        };
        let entry = (tag, m);
        let owners = by_sig.entry((&m.name, erasures)).or_default();
        if !owners.iter().any(|&o| same_declaration(o, entry)) {
            owners.push(entry);
        }
    }
    let mut signatures: Vec<(Signature<'a>, Vec<(usize, &'a Method<'db>)>)> =
        by_sig.into_iter().collect();
    signatures.sort_by(|((a, x), _), ((b, y), _)| (a.as_str(), x).cmp(&(b.as_str(), y)));
    let mut out = Vec::new();
    for ((name, _), owners) in signatures {
        if owners.iter().any(|(_, m)| !is_interface(m.owner)) {
            continue;
        }
        // A method another contributor's interface overrides, being its
        // subtype, isn't inherited.
        let effective: Vec<(usize, &Method<'db>)> = owners
            .iter()
            .copied()
            .filter(|(_, a)| {
                !owners
                    .iter()
                    .any(|(_, b)| b.owner != a.owner && overrides(b.owner, a.owner))
            })
            .collect();
        if effective.len() < 2 {
            continue;
        }
        let defaults = effective.iter().filter(|(_, m)| !m.is_abstract).count();
        let abstracts = effective.len() - defaults;
        let reason = if defaults >= 2 {
            InheritedConflictReason::UnrelatedDefaults
        } else if defaults == 1 && abstracts >= 1 && may_stay_abstract {
            InheritedConflictReason::DefaultAndAbstract
        } else if may_stay_abstract
            && defaults == 0
            && effective.iter().enumerate().any(|(i, &a)| {
                effective.iter().skip(i + 1).any(|&b| {
                    (a.1.owner != b.1.owner || a.0 != b.0)
                        && returns_compatible(a, b) == Some(false)
                })
            })
        {
            InheritedConflictReason::IncompatibleReturns
        } else {
            continue;
        };
        out.push(InheritedConflict {
            name: name.clone(),
            reason,
        });
    }
    out
}

/// What two methods of one generic supertype collide as, once `class`'s
/// type arguments substitute into it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ParameterizedCollisionKind {
    /// Two concrete methods, inherited by a class (javac's
    /// `concrete.inheritance.conflict`).
    ConcreteMethods,
    /// Two methods whose return types neither of which can stand for the
    /// other (`incompatible.diff.ret.same.type`).
    ReturnTypes,
}

/// Two methods of one generic supertype that coincide in `class`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterizedCollision<'db> {
    /// The direct supertype that declares both methods.
    pub supertype: TypeId<'db>,
    /// The methods' name.
    pub name: Name,
    /// How they collide.
    pub kind: ParameterizedCollisionKind,
}

/// The methods of each generic source class or interface `class` names as a
/// direct supertype that declare different signatures but have the same
/// parameter erasures read as members of `class` (JLS 8.4.8.4, 9.4.1.3), as
/// javac's `Check.checkCompatibleConcretes` and `firstDirectIncompatibility`
/// compare them: two concrete methods inherited by a class, or two whose
/// return types, read as members of `class`, neither of which can stand for
/// the other. A signature `class` declares itself is left to its own rules.
/// One collision per signature and supertype. Empty when a supertype
/// doesn't resolve.
pub fn parameterized_collisions<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
) -> Vec<ParameterizedCollision<'db>> {
    let Some(set) = closure_members(db, from, class) else {
        return Vec::new();
    };
    let methods = &set.methods;
    let Some(source) = db.lookup_file(from) else {
        return Vec::new();
    };
    let fim = vlie_name_resolution::file_import_map(db, source);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let is_class = set.shape_of(class).is_some_and(|s| s != Shape::Interface);
    let own: FxHashSet<(&Name, &[String])> = methods
        .iter()
        .filter(|m| m.owner == class)
        .filter_map(|m| Some((&m.name, m.erasures.as_deref()?)))
        .collect();
    let mut out = Vec::new();
    for &sid in set.direct(class) {
        if vlie_hir_queries::class_type_params(db, view, sid).is_empty() {
            continue;
        }
        // An interface's defaults that coincide are unrelated defaults, or a
        // default and an abstract method ([`inherited_interface_conflicts`]).
        let interface = set.is_interface(sid);
        let mut by_sig: FxHashMap<(&Name, &[String]), Vec<&Method<'db>>> = FxHashMap::default();
        for m in methods
            .iter()
            .filter(|m| m.owner == sid && !m.is_static && m.visibility != Visibility::Private)
        {
            let Some(erasures) = m.erasures.as_deref() else {
                continue;
            };
            let signature = (&m.name, erasures);
            if own.contains(&signature) {
                continue;
            }
            by_sig.entry(signature).or_default().push(m);
        }
        let mut groups: Vec<(Signature<'_>, Vec<&Method<'db>>)> = by_sig
            .into_iter()
            .filter(|(_, group)| group.len() >= 2)
            .map(|(sig, mut group)| {
                group.sort_by_key(|m| m.index);
                (sig, group)
            })
            .collect();
        groups.sort_by_key(|(_, group)| group[0].index);
        let mut reported: FxHashSet<(&Name, &[String])> = FxHashSet::default();
        for (signature, group) in groups {
            if !reported.insert(signature) {
                continue;
            }
            let declared: Vec<(&Method<'db>, Erasures)> = group
                .into_iter()
                .filter_map(|m| {
                    let as_declared = vlie_type_relations::member_parameters::erased_parameter_names(
                        db, view, sid, sid, m.index,
                    )?;
                    Some((m, as_declared))
                })
                .collect();
            'pair: for (i, (a, a_declared)) in declared.iter().enumerate() {
                for (b, b_declared) in declared.iter().skip(i + 1) {
                    if b_declared == a_declared {
                        continue;
                    }
                    if interface && !(a.is_abstract && b.is_abstract) {
                        continue;
                    }
                    let kind = if is_class && !a.is_abstract && !b.is_abstract {
                        ParameterizedCollisionKind::ConcreteMethods
                    } else if vlie_type_relations::member_parameters::inherited_returns_compatible(
                        db,
                        &fim,
                        class,
                        (a.owner, a.index),
                        (b.owner, b.index),
                    ) == Some(false)
                    {
                        ParameterizedCollisionKind::ReturnTypes
                    } else {
                        continue;
                    };
                    out.push(ParameterizedCollision {
                        supertype: sid,
                        name: a.name.clone(),
                        kind,
                    });
                    break 'pair;
                }
            }
        }
    }
    out
}

/// Whether javac marks the source enum `enum_class` abstract: a constant has
/// a class body, so the enum isn't implicitly final (JLS 8.9), and the enum
/// leaves an abstract method unimplemented (`ClassSymbol.markAbstractIfNeeded`).
/// A constant without a class body then creates an abstract class.
pub fn enum_marked_abstract<'db>(db: &'db dyn Db, from: FileId, enum_class: TypeId<'db>) -> bool {
    source_class(db, vlie_declaration_index::ClassViewKey::of_file(db, from), enum_class)
        .is_some_and(|item| item.is_implicitly_sealed_enum())
        && first_unimplemented_abstract(db, from, enum_class).is_some()
}

/// Whether a record implements `m` with a member it declares implicitly:
/// `java.lang.Record`'s `equals`, `hashCode` and `toString` (JLS 8.10.3).
fn implicitly_implemented<'db>(db: &'db dyn Db, class: TypeId<'db>, m: &Method<'db>) -> bool {
    m.owner.is(db, WellKnownType::JavaLangRecord)
        && source_or_local_kind(db, class) == Some(ClassKind::Record)
}

fn source_or_local_kind(db: &dyn Db, class: TypeId<'_>) -> Option<ClassKind> {
    match class.origin(db) {
        // Only a Java record is asked about, which every view reads alike.
        DeclOrigin::Source(_) => {
            source_class(db, vlie_declaration_index::ClassViewKey::POOL, class).map(|c| c.kind)
        }
        DeclOrigin::Local { .. } => vlie_hir_queries::local_class_item(db, class).map(|c| c.kind),
        _ => None,
    }
}

/// The item that declares the source class `t`.
pub fn source_class<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    t: TypeId<'db>,
) -> Option<vlie_item_tree::ClassItem> {
    let DeclOrigin::Source(file) = t.origin(db) else {
        return None;
    };
    let tree = vlie_declaration_index::declarations_in(db, view, db.lookup_file(file)?);
    let loc = vlie_declaration_index::locate_class_path(tree, &t.fqn(db).class_path)?;
    vlie_declaration_index::navigate_class_item(tree, &loc).cloned()
}

#[cfg(test)]
mod tests {
    use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
    use vlie_salsa::TestDb;
    use vlie_type_model::Nullability;

    use super::*;

    #[test]
    fn intersection_conflict_ignores_nullability_difference_on_shared_interface() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        db.add_java("package java.lang; public class Integer {}");
        let (_, file) = db.add_java(
            "interface I<E> { default void m() {} }\n\
             interface B extends I<String> {}\n\
             interface C extends I<Integer> {}\n",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file);
        let i_id = resolve_type_id_in_view(db, view, "", "I").expect("I");
        let b_id = resolve_type_id_in_view(db, view, "", "B").expect("B");
        let c_id = resolve_type_id_in_view(db, view, "", "C").expect("C");
        let string_not_null = Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, "java.lang", "String").expect("String"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let i_string = Type::new(
            db,
            TypeKind::Applied {
                base: i_id,
                args: Box::new([TypeArg::Invariant(string_not_null)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let b_ty = Type::new(
            db,
            TypeKind::Applied {
                base: b_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let c_ty = Type::new(
            db,
            TypeKind::Applied {
                base: c_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );

        assert_eq!(
            intersection_conflict(db, file, &[i_string, b_ty]),
            None,
            "I<String> (NotNull) & B (extending I<String> with Unknown nullability) share one declaration"
        );
        assert_eq!(
            intersection_conflict(db, file, &[i_string, c_ty]),
            Some(InheritedConflict {
                name: Name::new("m"),
                reason: InheritedConflictReason::UnrelatedDefaults,
            }),
            "I<String> & C (extending I<Integer>) must still report a conflict"
        );
    }
}

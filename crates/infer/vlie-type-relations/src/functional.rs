// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which interfaces a lambda or method reference converts to: the abstract
//! methods an interface declares and inherits (JLS 9.8, 9.9), and the rule of
//! the language the converted code is written in.

use rustc_hash::FxHashMap;
use vlie_salsa::TypeId;

use vlie_core::{KotlincChange, TargetVersions};

/// The rule that decides which interfaces a lambda or method reference
/// converts to, that of the language the converted code is written in.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SamRule {
    /// Java's (JLS 9.8): any non-sealed interface with one abstract method.
    #[default]
    Java,
    /// Kotlin's: a Kotlin `fun interface`, or a Java interface, with one abstract method.
    Kotlin,
    /// Kotlin's rule excluding `sealed` Java interfaces.
    KotlinUnsealed,
}

impl SamRule {
    /// The rule of code written in `language` at `versions`.
    pub fn of(language: vlie_salsa::Language, versions: &TargetVersions) -> Self {
        match language {
            vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript => {
                if versions.kotlinc_has(KotlincChange::NoSamConversionToSealedJava) {
                    Self::KotlinUnsealed
                } else {
                    Self::Kotlin
                }
            }
            _ => Self::Java,
        }
    }

    /// Whether this is a Kotlin SAM conversion rule.
    pub fn is_kotlin(self) -> bool {
        matches!(self, Self::Kotlin | Self::KotlinUnsealed)
    }
}

/// Outcome of classifying an interface's SAM target under a [`SamRule`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SamTarget {
    /// Known functional interface with one abstract method of this arity and `suspend` modifier.
    Known { arity: usize, suspend: bool },
    /// Known non-functional type.
    NotFunctional,
    /// Admitted interface whose abstract-method signatures could not be read.
    Unknown,
}

/// The declaration kind a SAM reader sees, including interfaces declared
/// in a Java body whose member identities are supplied by HIR.
fn sam_kind<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    base: TypeId<'db>,
) -> vlie_declaration_types::DeclKind {
    if let Some(item) = vlie_hir_queries::local_class_item(db, base) {
        return vlie_declaration_types::DeclKind::from(item.kind);
    }
    vlie_declaration_index::type_decl_in(db, view, base).kind(db)
}

fn admits_sam_rule<'db>(
    rule: SamRule,
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    base: TypeId<'db>,
) -> bool {
    match rule {
        SamRule::Java => !is_sealed_in_java(db, view, base),
        SamRule::Kotlin | SamRule::KotlinUnsealed => {
            match vlie_declaration_index::declaring_language(db, view, base) {
                Some(vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript) => {
                    admits_kotlin_fun_interface(db, view, base)
                        || is_kotlin_function_class(db, base)
                }
                _ => {
                    admits_java_sam(db, view, base)
                        && (rule == SamRule::Kotlin || !is_sealed_in_java(db, view, base))
                }
            }
        }
    }
}

/// Kotlin functional interface conversion requires the `fun` modifier on
/// the target declaration, even when its sole method is inherited from Java.
fn admits_kotlin_fun_interface<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    base: TypeId<'db>,
) -> bool {
    sam_kind(db, view, base) == vlie_declaration_types::DeclKind::FunInterface
}

/// Kotlin's Java SAM conversion accepts a Java interface without a `fun`
/// modifier. An unknown origin remains eligible for structural inspection.
fn admits_java_sam<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    base: TypeId<'db>,
) -> bool {
    matches!(
        sam_kind(db, view, base),
        vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::FunInterface
    )
}

/// Whether Java declares `base` as `sealed`. A Kotlin `sealed interface` is
/// one to a Java reader only from the bytecode target that records it.
fn is_sealed_in_java<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    base: TypeId<'db>,
) -> bool {
    if vlie_declaration_index::declaring_language(db, view, base)
        != Some(vlie_salsa::Language::Java)
    {
        return false;
    }
    let modifiers = vlie_hir_queries::local_class_item(db, base).map_or_else(
        || vlie_declaration_index::type_decl_in(db, view, base).modifiers(db),
        |item| item.modifiers,
    );
    modifiers.contains(vlie_item_tree::Modifiers::SEALED)
}

/// Whether `base` is a functional interface (JLS 9.9): `Some(false)` for a
/// class, an enum, a record, an annotation interface, or an interface whose
/// abstract methods, declared and inherited, are not exactly one, and
/// `None` when the hierarchy can't be read, a member's arity unknown, so a
/// caller reporting the answer reports only one it knows.
/// A library class is read through `view` (ADR-0620).
pub fn is_functional_interface<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    base: TypeId<'db>,
) -> Option<bool> {
    functional_shape(db, view, base, SamRule::Java)
        .map(|shape| matches!(shape, FunctionalShape::Functional { .. }))
}

/// Classifies `base`'s SAM target under `rule`, distinguishing a known
/// non-functional type from an admitted interface whose signatures could not
/// be read.
pub fn sam_target<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    base: TypeId<'db>,
    rule: SamRule,
) -> SamTarget {
    if !matches!(
        sam_kind(db, view, base),
        vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::FunInterface
    ) || !admits_sam_rule(rule, db, view, base)
    {
        return SamTarget::NotFunctional;
    }
    let mut methods: Vec<AbstractMethod<'_>> = Vec::new();
    if abstract_signatures(db, view, base, &mut methods).is_none() {
        return SamTarget::Unknown;
    }
    match methods.as_slice() {
        [method] => SamTarget::Known {
            arity: method.arity,
            suspend: method.suspend,
        },
        _ => SamTarget::NotFunctional,
    }
}

/// What the abstract methods of an interface make it (JLS 9.8): a functional
/// interface, or the reason it is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FunctionalShape<'db> {
    /// One abstract method, up to override-equivalence: the member
    /// `method` of its declaring interface, with every other member of the
    /// same signature the interface inherits along with it, whose return
    /// types one of them must be substitutable for (JLS 9.9).
    Functional {
        method: (TypeId<'db>, u32),
        merged: Vec<(TypeId<'db>, u32)>,
    },
    /// A class, an enum, a record or an annotation interface.
    NotInterface,
    /// An interface the rule asked for admits no lambda of: to Kotlin, a
    /// Kotlin interface declared without `fun`.
    NotFunInterface,
    /// An interface with no abstract method.
    NoAbstracts,
    /// An interface with abstract methods of more than one signature.
    SeveralAbstracts,
}

/// What `base` is as a target of a lambda or method reference written in
/// `rule`'s language (JLS 9.8), or `None` when its hierarchy or a member's
/// arity can't be read, so a caller reporting the answer reports only one it
/// knows.
pub fn functional_shape<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    base: TypeId<'db>,
    rule: SamRule,
) -> Option<FunctionalShape<'db>> {
    match sam_kind(db, view, base) {
        vlie_declaration_types::DeclKind::Interface
        | vlie_declaration_types::DeclKind::FunInterface => {
            if !admits_sam_rule(rule, db, view, base) {
                return Some(FunctionalShape::NotFunInterface);
            }
            let mut methods: Vec<AbstractMethod<'db>> = Vec::new();
            abstract_signatures(db, view, base, &mut methods)?;
            Some(match methods.as_slice() {
                [] => FunctionalShape::NoAbstracts,
                [method] => FunctionalShape::Functional {
                    method: (method.owner, method.member_index),
                    merged: method.merged.clone(),
                },
                _ => FunctionalShape::SeveralAbstracts,
            })
        }
        vlie_declaration_types::DeclKind::Class
        | vlie_declaration_types::DeclKind::Enum
        | vlie_declaration_types::DeclKind::Record
        | vlie_declaration_types::DeclKind::AnnotationDecl
        | vlie_declaration_types::DeclKind::Object
        | vlie_declaration_types::DeclKind::CompanionObject
        | vlie_declaration_types::DeclKind::ValueClass => Some(FunctionalShape::NotInterface),
        _ => None,
    }
}

/// One method an interface declares or inherits, known by its name and
/// arity and by the declaration and member that declare it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AbstractMethod<'db> {
    name: vlie_item_tree::Name,
    arity: usize,
    suspend: bool,
    owner: TypeId<'db>,
    member_index: u32,
    /// The members of other declarations whose signatures are
    /// override-equivalent to this one's, inherited along with it.
    merged: Vec<(TypeId<'db>, u32)>,
}

/// Whether methods are an overriding declaration and its ancestor or two
/// methods inherited together.
#[derive(Copy, Clone, PartialEq, Eq)]
enum MethodComparison {
    Override,
    Inherited,
}

type ErasedParamCache<'db> = FxHashMap<(TypeId<'db>, u32), Option<Box<[String]>>>;

impl<'db> AbstractMethod<'db> {
    /// Whether `self` and `other`, read as members of `root`, are one
    /// method: the same member reached twice, or methods of two
    /// declarations whose signatures are override-equivalent. Parameter
    /// erasures first filter the candidates after substitution; distinct
    /// declarations of one interface compare their substituted signatures
    /// as well (JLS 8.4.2, 9.4.1). `None` when the required signatures can't
    /// be read, so the caller treats the
    /// interface's functional shape as unknown rather than merging
    /// unrelated methods.
    fn same_method(
        &self,
        db: &'db dyn vlie_salsa::Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        root: TypeId<'db>,
        other: &AbstractMethod<'db>,
        comparison: MethodComparison,
        erased_cache: &mut ErasedParamCache<'db>,
    ) -> Option<bool> {
        if self.name != other.name || self.arity != other.arity {
            return Some(false);
        }
        if self.owner == other.owner && self.member_index == other.member_index {
            return Some(true);
        }
        let ensure_erased = |cache: &mut ErasedParamCache<'db>, m: &AbstractMethod<'db>| {
            cache.entry((m.owner, m.member_index)).or_insert_with(|| {
                crate::member_parameters::erased_parameter_names(
                    db,
                    view,
                    root,
                    m.owner,
                    m.member_index,
                )
            });
        };
        ensure_erased(erased_cache, self);
        ensure_erased(erased_cache, other);
        let own = erased_cache
            .get(&(self.owner, self.member_index))
            .and_then(|v| v.as_deref())?;
        let inherited = erased_cache
            .get(&(other.owner, other.member_index))
            .and_then(|v| v.as_deref())?;
        if own == inherited {
            // Distinct declarations of one interface can acquire the same
            // signature in a parameterized subinterface (JLS 9.8). Their
            // substituted types must actually be override-equivalent, since
            // List<String> and List<Integer> have one erasure but two signatures.
            if self.owner == other.owner {
                let read = |m: &AbstractMethod<'db>| {
                    crate::member_parameters::member_parameters_in_view(
                        db,
                        view,
                        root,
                        m.owner,
                        m.member_index,
                    )
                };
                let (a, b) = (read(self)?, read(other)?);
                return Some(a.subsignature(db, root, &b)? || b.subsignature(db, root, &a)?);
            }
            return Some(true);
        }
        // A Kotlin non-null primitive also overrides a Java platform wrapper
        // (e.g. Int overrides Integer). This applies to an actual override,
        // not to two unrelated inherited declarations: kotlinc counts those
        // as separate abstract methods when their JVM signatures differ.
        if comparison != MethodComparison::Override
            || !view.target_platform(db).uses_jvm()
            || !matches!(
                vlie_declaration_index::declaring_language(db, view, self.owner),
                Some(vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript)
            )
            || vlie_declaration_index::declaring_language(db, view, other.owner)
                != Some(vlie_salsa::Language::Java)
        {
            return Some(false);
        }
        Some(
            own.len() == inherited.len()
                && own.iter().zip(inherited.iter()).all(|(kotlin, java)| {
                    kotlin == java
                        || vlie_type_model::PrimitiveType::from_boxed_class_name(java)
                            .is_some_and(|primitive| primitive.kotlin_name() == kotlin)
                }),
        )
    }
}

/// Whether the directed graph `direct_edges` contains any cycle, checked in
/// `O(V + E)` time via iterative 3-color DFS.
fn has_cycle(direct_edges: &[Vec<usize>]) -> bool {
    let n = direct_edges.len();
    // 0 = unvisited, 1 = on current DFS stack, 2 = finished
    let mut state = vec![0u8; n];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for start in 0..n {
        if state[start] != 0 {
            continue;
        }
        state[start] = 1;
        stack.push((start, 0));
        while let Some((node, edge_idx)) = stack.last_mut() {
            let u = *node;
            if *edge_idx < direct_edges[u].len() {
                let v = direct_edges[u][*edge_idx];
                *edge_idx += 1;
                match state[v] {
                    1 => return true,
                    0 => {
                        state[v] = 1;
                        stack.push((v, 0));
                    }
                    _ => {}
                }
            } else {
                state[u] = 2;
                stack.pop();
            }
        }
    }
    false
}

/// Adds to `out` every abstract method `root` declares or inherits through
/// its superinterfaces, read as members of `root`, once each, after
/// eliminating methods overridden by a declaration (abstract or default) in a
/// strict subinterface (JLS 9.4.1, 9.8, 9.9). Static and private interface
/// methods are neither inherited nor overriding. `None` when a member's arity
/// is unknown, two same-name and same-arity methods have unreadable parameter
/// erasures, or the superinterface hierarchy contains a cycle.
fn abstract_signatures<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    root: TypeId<'db>,
    out: &mut Vec<AbstractMethod<'db>>,
) -> Option<()> {
    // 1. Walk the superinterface closure of `root` in a single pass, building
    //    `iface_to_idx` and `direct_edges` in O(V + E).
    let mut interfaces: Vec<TypeId<'db>> = Vec::new();
    let mut iface_to_idx: FxHashMap<TypeId<'db>, usize> = FxHashMap::default();
    let mut direct_edges: Vec<Vec<usize>> = Vec::new();
    iface_to_idx.insert(root, 0);
    interfaces.push(root);
    direct_edges.push(Vec::new());
    let mut cursor = 0;
    while cursor < interfaces.len() {
        let iface = interfaces[cursor];
        let sups = vlie_name_resolution::resolved_interfaces_in(db, view, iface);
        let mut edges = Vec::with_capacity(sups.len());
        for &sup in sups.iter() {
            let sup_idx = if let Some(&existing) = iface_to_idx.get(&sup) {
                existing
            } else {
                let next = interfaces.len();
                iface_to_idx.insert(sup, next);
                interfaces.push(sup);
                direct_edges.push(Vec::new());
                next
            };
            if !edges.contains(&sup_idx) {
                edges.push(sup_idx);
            }
        }
        direct_edges[cursor] = edges;
        cursor += 1;
    }

    // Any cycle in the superinterface hierarchy leaves the functional shape
    // unknown, checked in O(V + E) before allocating any reachability matrix.
    if has_cycle(&direct_edges) {
        return None;
    }
    let n = interfaces.len();

    // 2. Collect every non-static, non-private, non-Object instance method
    //    (both abstract and default/concrete) declared in the closure.
    struct ClosureMethod<'db> {
        method: AbstractMethod<'db>,
        owner_idx: usize,
        is_abstract: bool,
    }
    let mut all_methods: Vec<ClosureMethod<'db>> = Vec::new();
    for (owner_idx, &iface) in interfaces.iter().enumerate() {
        let mut collect = |index,
                           name: &vlie_item_tree::Name,
                           modifiers: vlie_item_tree::Modifiers,
                           visibility: vlie_item_tree::Visibility,
                           arity: Option<usize>| {
            if modifiers.contains(vlie_item_tree::Modifiers::STATIC)
                || visibility == vlie_item_tree::Visibility::Private
            {
                return Some(());
            }
            // An unreadable arity can hide an override of an inherited
            // abstract method, so the functional shape remains unknown.
            let arity = arity?;
            if redeclares_object_method_with_arity(db, view, iface, name.as_str(), index, arity) {
                return Some(());
            }
            all_methods.push(ClosureMethod {
                method: AbstractMethod {
                    name: name.clone(),
                    arity,
                    suspend: modifiers.contains(vlie_item_tree::Modifiers::SUSPEND),
                    owner: iface,
                    member_index: index,
                    merged: Vec::new(),
                },
                owner_idx,
                is_abstract: modifiers.contains(vlie_item_tree::Modifiers::ABSTRACT),
            });
            Some(())
        };
        if vlie_hir_queries::is_local_or_anonymous(db, iface) {
            for (index, method) in vlie_hir_queries::local_or_anon_declared_methods(db, iface)? {
                collect(
                    index,
                    &method.name,
                    method.modifiers,
                    method.visibility,
                    Some(method.params.len()),
                )?;
            }
        } else {
            let decl = vlie_declaration_index::type_decl_in(db, view, iface);
            for m in decl.members(db).iter() {
                if matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Method { .. }
                ) {
                    collect(
                        m.member_index,
                        &m.name,
                        m.modifiers,
                        m.visibility,
                        decl.member_param_count(db, m.member_index),
                    )?;
                }
            }
        }
    }

    // 3. Eliminate every method overridden by a method (abstract or default)
    //    declared in a strict subinterface within the closure (JLS 9.4.1, 9.8).
    //    Skip building the V×V reachability matrix when there is only one
    //    interface or no cross-owner `(name, arity)` collision exists.
    let has_cross_owner_collision = n > 1 && {
        let mut first_owner: FxHashMap<(&str, usize), usize> = FxHashMap::default();
        let mut collision = false;
        for m in &all_methods {
            let key = (m.method.name.as_str(), m.method.arity);
            match first_owner.get(&key) {
                Some(&prev_owner) if prev_owner != m.owner_idx => {
                    collision = true;
                    break;
                }
                Some(_) => {}
                None => {
                    first_owner.insert(key, m.owner_idx);
                }
            }
        }
        collision
    };

    let mut erased_cache: ErasedParamCache<'db> = FxHashMap::default();
    let mut surviving_abstracts: Vec<AbstractMethod<'db>> = Vec::new();
    if has_cross_owner_collision {
        let mut reaches = vec![vec![false; n]; n];
        for start in 0..n {
            let mut work: Vec<usize> = direct_edges[start].clone();
            while let Some(cur) = work.pop() {
                if reaches[start][cur] {
                    continue;
                }
                reaches[start][cur] = true;
                work.extend_from_slice(&direct_edges[cur]);
            }
        }
        for (i, cand) in all_methods.iter().enumerate() {
            if !cand.is_abstract {
                continue;
            }
            let mut overridden = false;
            for (j, other) in all_methods.iter().enumerate() {
                if i == j {
                    continue;
                }
                let strictly_below = reaches[other.owner_idx][cand.owner_idx];
                if strictly_below
                    && other.method.same_method(
                        db,
                        view,
                        root,
                        &cand.method,
                        MethodComparison::Override,
                        &mut erased_cache,
                    )?
                {
                    overridden = true;
                    break;
                }
            }
            if !overridden {
                surviving_abstracts.push(cand.method.clone());
            }
        }
    } else {
        for cand in all_methods {
            if cand.is_abstract {
                surviving_abstracts.push(cand.method);
            }
        }
    }

    // 4. Merge override-equivalent surviving abstract methods (JLS 9.9).
    for method in surviving_abstracts {
        let mut found = None;
        for (i, o) in out.iter().enumerate() {
            if o.same_method(
                db,
                view,
                root,
                &method,
                MethodComparison::Inherited,
                &mut erased_cache,
            )? {
                found = Some(i);
                break;
            }
        }
        match found {
            Some(i) => {
                let existing = &mut out[i];
                let keys =
                    std::iter::once((method.owner, method.member_index)).chain(method.merged);
                for key in keys {
                    if key != (existing.owner, existing.member_index)
                        && !existing.merged.contains(&key)
                    {
                        existing.merged.push(key);
                    }
                }
            }
            None => out.push(method),
        }
    }
    Some(())
}

/// Whether the method `name` at `member_index` of `owner` has the signature
/// of one of `Object`'s public instance methods that an interface can
/// redeclare, `equals(Object)`, `hashCode()` or `toString()`, so it doesn't
/// count toward a functional interface's one abstract method (JLS 9.8):
/// every class implements it already, as `Comparator` redeclares
/// `equals(Object)`. `equals(String)` is no such method. An `equals` whose
/// parameter type can't be read is taken to be one.
pub fn redeclares_object_method<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
    member_index: u32,
) -> bool {
    let arity = if vlie_hir_queries::is_local_or_anonymous(db, owner) {
        vlie_hir_queries::local_or_anon_member_method(db, owner, member_index)
            .map(|method| method.params.len())
    } else {
        vlie_declaration_index::type_decl_in(db, view, owner).member_param_count(db, member_index)
    };
    arity.is_some_and(|arity| {
        redeclares_object_method_with_arity(db, view, owner, name, member_index, arity)
    })
}

fn redeclares_object_method_with_arity<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
    member_index: u32,
    arity: usize,
) -> bool {
    match (name, arity) {
        ("hashCode" | "toString", 0) => true,
        ("equals", 1) => {
            crate::member_parameters::erased_parameter_names(db, view, owner, owner, member_index)
                .is_none_or(|names| {
                    names
                        .first()
                        .is_some_and(|n| n == "java.lang.Object" || n == "kotlin.Any")
                })
        }
        _ => false,
    }
}

pub use vlie_type_views::function_class::{is_kotlin_function_class, is_kotlin_function_type};

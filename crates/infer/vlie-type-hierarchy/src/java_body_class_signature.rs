// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `J06003`, `J06010`, `J06007` and `J06001` for a type in the signature of
//! a Java local or anonymous class that names no type (javac's
//! `ref.ambiguous`, `cant.access`, `cant.resolve` and `doesnt.exist`).
//!
//! The semantic validator reports a signature type of a class the item tree
//! declares; a class declared in a body has no class path for its lookup to
//! follow, so its signatures are read here, in the scopes inference types
//! them in (`supertypes::body_class_signature_name`): the member's own type
//! parameters, then the class's scope and the scopes around it, then the
//! file's imports and package. A qualified name reads its head as a simple
//! name there, and as a package when nothing there has it (JLS 6.5.5.2). The
//! code for a name nothing names is decided as for a named class
//! (`vlie_source_index::unresolved_type_name`).

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{BodyClassSignaturePlace, BodyClassSignatureType};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_type_model::TypeKind;

use crate::supertypes::{SignatureScope, SignatureTypeName};

/// The diagnostics for the signatures of every local and anonymous class
/// the Java `file` declares, at any depth.
pub fn java_body_class_signature_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    let fim = vlie_name_resolution::import_map::file_import_map(db, file);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, fim.file);
    let mut out = Vec::new();
    for (class, signature) in vlie_hir_queries::java_body_class_signatures(db, file) {
        let pass = Pass {
            db,
            fim: &fim,
            view,
            class,
        };
        for sig in &signature {
            pass.report(sig, &mut out);
        }
    }
    out
}

/// What a simple type name names in a signature of a body class.
enum Named<'db> {
    /// A class or interface.
    Class(TypeId<'db>),
    /// Two member types the classes around the signature inherit.
    Ambiguous,
    /// A type variable whose bounds are these classes, each bound that is
    /// another type variable replaced by that variable's, and `Object` alone
    /// for one declared with none (JLS 4.4, 4.9).
    TypeVariable(Vec<TypeId<'db>>),
    /// A type variable a bound of which is no class this lookup follows: a
    /// type that names nothing, which is reported where it is written, or a
    /// cycle of type variables. Its member types aren't followed.
    OpaqueTypeVariable,
    /// No type in scope.
    Nothing,
}

/// Result of looking up a member type across a type variable's bounds.
enum BoundMember<'db> {
    One(TypeId<'db>),
    Ambiguous,
    None,
}

/// The reading of the signatures of one body class.
struct Pass<'a, 'db> {
    db: &'db dyn Db,
    fim: &'a vlie_name_resolution::FileImportMap<'db>,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
}

impl<'db> Pass<'_, 'db> {
    /// The diagnostic for `sig`, if it names no type.
    fn report(&self, sig: &BodyClassSignatureType, out: &mut Vec<Diagnostic>) {
        let names: Vec<&str> = sig.names.iter().map(SmolStr::as_str).collect();
        if names.len() != sig.segments.len() || sig.dots.len() + 1 != names.len() {
            return;
        }
        let [head, rest @ ..] = names.as_slice() else {
            return;
        };
        if head.is_empty() || (rest.is_empty() && *head == "var") {
            return;
        }
        let scope = SignatureScope::of(sig.place);
        match self.simple(sig, scope, head, &mut Vec::new()) {
            Named::Class(tid) => self.report_members(sig, &names, 1, tid, out),
            Named::Ambiguous => out.push(Diagnostic::new(
                DiagnosticKind::AmbiguousReference,
                sig.segments[0],
            )),
            Named::TypeVariable(bounds) => {
                let Some(member) = rest.first() else {
                    return;
                };
                // In the supertype clause of the class declaring the
                // variable, the selection is J09001's (`in_own_supertype_clause`).
                if sig.place == BodyClassSignaturePlace::SupertypeClause
                    && self.own_type_param(head)
                {
                    return;
                }
                // javac selects the member type from the variable's bounds
                // (JLS 4.9, 6.5.5.2).
                match self.bound_member(&bounds, member) {
                    BoundMember::One(tid) => self.report_members(sig, &names, 2, tid, out),
                    BoundMember::Ambiguous => out.push(Diagnostic::new(
                        DiagnosticKind::AmbiguousReference,
                        sig.segments[1],
                    )),
                    BoundMember::None => out.push(missing_member(sig, 1, member)),
                }
            }
            Named::OpaqueTypeVariable => {}
            Named::Nothing => self.report_unresolved(sig, &names, out),
        }
    }

    /// J06007 at the first of `names` from `from` on that the type `tid`,
    /// which the names before it name, has no member type of.
    fn report_members(
        &self,
        sig: &BodyClassSignatureType,
        names: &[&str],
        from: usize,
        tid: TypeId<'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let mut owner = tid;
        for (i, segment) in names.iter().enumerate().skip(from) {
            // javac stops at a class it can't complete, which is that class
            // file's error.
            if vlie_name_resolution::uncompletable_prefix(self.db, self.fim.file, 1, |_| {
                Some(owner)
            })
            .is_some()
            {
                return;
            }
            match crate::supertypes::nested_type_in(self.db, self.view, owner, segment) {
                Some(next) => owner = next,
                None => {
                    out.push(missing_member(sig, i, segment));
                    return;
                }
            }
        }
    }

    /// The diagnostic for `names`, whose first name names nothing in scope:
    /// a longer prefix that names a type of a package reads the rest as its
    /// member types; otherwise the code is the one a named class's signature
    /// gets (`vlie_source_index::unresolved_type_name`).
    fn report_unresolved(
        &self,
        sig: &BodyClassSignatureType,
        names: &[&str],
        out: &mut Vec<Diagnostic>,
    ) {
        if let Some((end, tid)) =
            (2..=names.len()).find_map(|end| self.package_type(&names[..end]).map(|tid| (end, tid)))
        {
            self.report_members(sig, names, end, tid, out);
            return;
        }
        let written = vlie_source_index::WrittenTypeName {
            names,
            segments: &sig.segments,
            dots: &sig.dots,
        };
        out.extend(vlie_source_index::unresolved_type_name(
            self.db, self.fim, written, false,
        ));
    }

    /// What the simple name `name` names where `sig` is written, in
    /// `scope`. `expanding` holds the member type variables whose bounds
    /// are being read, so a cycle of them ends.
    fn simple(
        &self,
        sig: &BodyClassSignatureType,
        scope: SignatureScope,
        name: &str,
        expanding: &mut Vec<SmolStr>,
    ) -> Named<'db> {
        // The member's own type variables shadow every outer type (JLS
        // 6.4.1).
        if let Some(param) = sig
            .member_type_params
            .iter()
            .find(|tp| tp.name.as_str() == name)
        {
            if expanding.iter().any(|n| n.as_str() == name) {
                return Named::OpaqueTypeVariable;
            }
            expanding.push(SmolStr::new(name));
            let named = self.written_bounds(sig, scope, &param.bounds, expanding);
            expanding.pop();
            return named;
        }
        match crate::supertypes::body_class_signature_name(
            self.db, self.view, self.fim, self.class, scope, name,
        ) {
            Some(SignatureTypeName::Class(tid)) => Named::Class(tid),
            Some(SignatureTypeName::Ambiguous(_)) => Named::Ambiguous,
            Some(SignatureTypeName::TypeVariable { owner, index }) => {
                self.declared_bounds(owner, index, &mut Vec::new())
            }
            None => Named::Nothing,
        }
    }

    /// Whether `name` is one of the class's own type parameters.
    fn own_type_param(&self, name: &str) -> bool {
        vlie_hir_queries::class_type_params(self.db, self.view, self.class)
            .iter()
            .any(|tp| tp.name.as_str() == name)
    }

    /// The member type `member` selected from a type variable's bounds
    /// (JLS 4.9, 6.5.5.2): unique when every bound that supplies one names the
    /// same type, ambiguous when two bounds supply distinct types.
    fn bound_member(&self, bounds: &[TypeId<'db>], member: &str) -> BoundMember<'db> {
        let mut found: Option<TypeId<'db>> = None;
        for &bound in bounds {
            let Some(tid) = crate::supertypes::nested_type_in(self.db, self.view, bound, member)
            else {
                continue;
            };
            match found {
                None => found = Some(tid),
                Some(prev) if prev == tid => {}
                Some(_) => return BoundMember::Ambiguous,
            }
        }
        match found {
            Some(tid) => BoundMember::One(tid),
            None => BoundMember::None,
        }
    }

    /// The type variable `owner`'s `index`-th, by its declared bounds, each
    /// bound that is a type variable followed to that variable's. `seen`
    /// holds the variables currently being followed, so a cycle of them ends
    /// without misclassifying a non-cyclic diamond as cyclic.
    fn declared_bounds(
        &self,
        owner: TypeId<'db>,
        index: u16,
        seen: &mut Vec<(TypeId<'db>, u16)>,
    ) -> Named<'db> {
        if seen.contains(&(owner, index)) {
            return Named::OpaqueTypeVariable;
        }
        seen.push((owner, index));
        let result = self.declared_bounds_inner(owner, index, seen);
        seen.pop();
        result
    }

    fn declared_bounds_inner(
        &self,
        owner: TypeId<'db>,
        index: u16,
        seen: &mut Vec<(TypeId<'db>, u16)>,
    ) -> Named<'db> {
        let Some(bounds) =
            crate::declared_bounds::declared_bounds_as_written(self.db, self.view, owner, index)
        else {
            return Named::OpaqueTypeVariable;
        };
        let mut classes = Vec::new();
        for bound in bounds {
            let parts = match bound.kind(self.db) {
                TypeKind::Intersection(parts) => parts.as_ref(),
                _ => std::slice::from_ref(&bound),
            };
            for part in parts {
                match part.kind(self.db) {
                    TypeKind::Applied { base, .. } if !is_error_class(self.db, *base) => {
                        classes.push(*base);
                    }
                    TypeKind::TypeParam { owner, index } => {
                        match self.declared_bounds(*owner, *index, seen) {
                            Named::TypeVariable(of) => classes.extend(of),
                            _ => return Named::OpaqueTypeVariable,
                        }
                    }
                    _ => return Named::OpaqueTypeVariable,
                }
            }
        }
        self.with_object(classes)
    }

    /// A type variable `sig`'s member declares with the bounds `bounds`, as
    /// written there, each bound read as a type the signature names.
    fn written_bounds(
        &self,
        sig: &BodyClassSignatureType,
        scope: SignatureScope,
        bounds: &[TypeRef],
        expanding: &mut Vec<SmolStr>,
    ) -> Named<'db> {
        let mut classes = Vec::new();
        for bound in bounds {
            let Some(bound_names) = written_names(bound) else {
                return Named::OpaqueTypeVariable;
            };
            for names in bound_names {
                let [head, rest @ ..] = names.as_slice() else {
                    return Named::OpaqueTypeVariable;
                };
                let class = match self.simple(sig, scope, head, expanding) {
                    Named::Class(tid) => self.member_path(tid, rest),
                    Named::TypeVariable(of) => match rest {
                        [] => {
                            classes.extend(of);
                            continue;
                        }
                        [member, more @ ..] => match self.bound_member(&of, member) {
                            BoundMember::One(tid) => self.member_path(tid, more),
                            BoundMember::Ambiguous | BoundMember::None => None,
                        },
                    },
                    Named::Nothing => (2..=names.len()).find_map(|end| {
                        let tid = self.package_type(&names[..end])?;
                        self.member_path(tid, &names[end..])
                    }),
                    Named::Ambiguous | Named::OpaqueTypeVariable => None,
                };
                match class {
                    Some(tid) => classes.push(tid),
                    None => return Named::OpaqueTypeVariable,
                }
            }
        }
        self.with_object(classes)
    }

    /// The member type `rest` name in turn below `start`.
    fn member_path(&self, start: TypeId<'db>, rest: &[&str]) -> Option<TypeId<'db>> {
        rest.iter().try_fold(start, |owner, segment| {
            crate::supertypes::nested_type_in(self.db, self.view, owner, segment)
        })
    }

    /// The class `names` name read as a package and a class of it, the
    /// last name the class's.
    fn package_type(&self, names: &[&str]) -> Option<TypeId<'db>> {
        let (name, qualifier) = names.split_last()?;
        let qualifier: Box<[Name]> = qualifier.iter().map(|n| Name::new(*n)).collect();
        let tid = vlie_name_resolution::resolve_type_ref_to_id(
            self.db,
            self.fim,
            &TypeRef::named(qualifier, Name::new(*name)),
        )?;
        (!is_error_class(self.db, tid)).then_some(tid)
    }

    /// A type variable bounded by `classes`, `Object` for none.
    fn with_object(&self, mut classes: Vec<TypeId<'db>>) -> Named<'db> {
        if classes.is_empty() {
            match vlie_declaration_index::resolve_type_id_in_view(
                self.db,
                self.view,
                "java.lang",
                "Object",
            ) {
                Some(object) => classes.push(object),
                None => return Named::OpaqueTypeVariable,
            }
        }
        Named::TypeVariable(classes)
    }
}

/// The names of each class type `type_ref` writes, flattening any intersection
/// bound (`A & B`) in order; `None` if any component is not a named type.
fn written_names(type_ref: &TypeRef) -> Option<Vec<Vec<&str>>> {
    let mut out = Vec::new();
    let mut stack = vec![type_ref];
    while let Some(current) = stack.pop() {
        match current.unannotated() {
            TypeRef::Intersection(parts) => {
                for part in parts.iter().rev() {
                    stack.push(part);
                }
            }
            TypeRef::Named {
                qualifier, name, ..
            } => {
                out.push(
                    qualifier
                        .iter()
                        .chain(std::iter::once(name))
                        .map(|n| n.as_str())
                        .collect(),
                );
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Whether `tid` stands for a class that doesn't exist, as a single-type
/// import of one gives it, which names no type.
fn is_error_class(db: &dyn Db, tid: TypeId<'_>) -> bool {
    matches!(tid.origin_ref(db), DeclOrigin::Error)
}

/// J06007 for the `index`-th name of `sig`, a member type `segment` the
/// type its qualifier names doesn't have, at the `.` before it, where javac
/// reports `cant.resolve.location`.
fn missing_member(sig: &BodyClassSignatureType, index: usize, segment: &str) -> Diagnostic {
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        sig.segments[index],
        [SmolStr::new(segment)],
    );
    match index.checked_sub(1).and_then(|i| sig.dots.get(i)) {
        Some(&dot) => diagnostic.with_reported_at(dot),
        None => diagnostic,
    }
}

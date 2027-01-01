// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java source nullability at the declaration boundary.

/// Candidate annotation selection for source nullability.
pub mod candidates;

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_type_model::Nullability;
use vlie_type_model::mapping::{
    NullabilityAnnotationFamily, classify_nullability_annotation, is_nullability_annotation_name,
    nullability_annotation_family,
};

use crate::{
    ClassViewKey, class_item_for_fqn, classpath_type_id_from, visible_types, workspace_type_index,
};
use vlie_item_tree::queries::item_tree;
use vlie_item_tree::{
    Annotation, ClassItem, ImportItem, Item, ItemTree, MemberItem, Name, ParamItem, TypeParam,
    TypeRef, Visibility,
};

/// The Java source declaration view, with nullability classified only after
/// the file's annotation names can be resolved. It preserves the written
/// declaration types before extension augmentation, which also supplies
/// the expected types of Java field initializers.
#[salsa::tracked(returns(ref))]
pub fn normalized_java_declarations(db: &dyn Db, file: SourceFile) -> Arc<ItemTree> {
    let raw = item_tree(db, file);
    let mut scope = None;
    // Share unmodified declarations and only copy the tree if a class's
    // resolved annotations actually change one of its types.
    let mut tree = raw.clone();
    for (index, item) in raw.items.iter().enumerate() {
        let Item::Class(class) = item else { continue };
        if !candidates::contains_candidate(class) {
            continue;
        }
        let mut normalized = (**class).clone();
        scope
            .get_or_insert_with(|| AnnotationScope::new(db, raw))
            .normalize_class(&mut normalized);
        if normalized != **class {
            Arc::make_mut(&mut tree).items[index] = Item::Class(Arc::new(normalized));
        }
    }
    tree
}

/// Classify a re-extracted local class's declaration in its file's scope.
/// The CST extraction itself stays independent of name resolution.
pub fn normalize_java_class_declaration(db: &dyn Db, file: SourceFile, class: &mut ClassItem) {
    if file.language(db) == vlie_salsa::Language::Java {
        AnnotationScope::new(db, item_tree(db, file)).normalize_class(class);
    }
}

/// Classify members re-extracted from a local or anonymous class's body.
pub fn normalize_java_member_declarations(
    db: &dyn Db,
    file: SourceFile,
    members: &mut [MemberItem],
) {
    if file.language(db) != vlie_salsa::Language::Java {
        return;
    }
    AnnotationScope::new(db, item_tree(db, file)).normalize_scopes(DeclarationScope::Body(members));
}

fn dotted(path: &[Name]) -> String {
    path.iter().map(Name::as_str).collect::<Vec<_>>().join(".")
}

/// A named class or an anonymous member scope, including an enum constant's
/// class body (JLS 8.9.1).
enum DeclarationScope<'a> {
    Class(&'a mut ClassItem),
    Body(&'a mut [MemberItem]),
}

fn nested_names(members: &[MemberItem]) -> impl Iterator<Item = Name> + '_ {
    members.iter().filter_map(|member| match member {
        MemberItem::Nested(class) => class.name.clone(),
        _ => None,
    })
}

/// Classification cached per distinct written annotation spelling in a file.
#[derive(Copy, Clone)]
struct ResolvedNullability {
    nullability: Nullability,
    family: Option<NullabilityAnnotationFamily>,
}

fn classify_resolved(fqn: &str) -> Option<ResolvedNullability> {
    Some(ResolvedNullability {
        nullability: classify_nullability_annotation(fqn)?,
        family: nullability_annotation_family(fqn),
    })
}

enum PackageMatch<'db> {
    None,
    One(TypeId<'db>),
    Ambiguous,
}

/// All recognized annotation families name top-level types. Resolve their
/// names using the file header and the raw source index (JLS 6.4.1, 6.5.5,
/// 7.5); reading normalized declarations during lookup would form a cycle.
struct AnnotationScope<'db> {
    db: &'db dyn Db,
    tree: &'db ItemTree,
    package: String,
    cache: FxHashMap<SmolStr, Option<ResolvedNullability>>,
}

impl<'db> AnnotationScope<'db> {
    fn new(db: &'db dyn Db, tree: &'db ItemTree) -> Self {
        Self {
            db,
            tree,
            package: tree
                .package
                .as_ref()
                .map(|p| dotted(p.segments()))
                .unwrap_or_default(),
            cache: FxHashMap::default(),
        }
    }

    fn lookup(&self, package: &str, name: &str) -> Option<TypeId<'db>> {
        let index = workspace_type_index(self.db);
        visible_types(self.db, self.tree.file, index.lookup(package, name))
            .first()
            .copied()
            .or_else(|| classpath_type_id_from(self.db, self.tree.file, package, name))
    }

    fn accessible(&self, tid: TypeId<'db>) -> bool {
        let visibility = match tid.origin(self.db) {
            DeclOrigin::Source(file) => self.db.lookup_file(file).and_then(|file| {
                class_item_for_fqn(item_tree(self.db, file), tid.fqn_ref(self.db))
                    .map(|class| class.visibility)
            }),
            _ => Some(
                crate::type_decl_in(self.db, ClassViewKey::of_file(self.db, self.tree.file), tid)
                    .visibility(self.db),
            ),
        };
        match visibility {
            Some(Visibility::Public) => true,
            Some(Visibility::PackagePrivate | Visibility::Protected) => {
                tid.fqn_ref(self.db).package.as_str() == self.package
            }
            _ => false,
        }
    }

    /// Conflicting single imports leave the name unknown.
    fn single_import(&self, name: &str) -> Option<Option<String>> {
        // A single-static-import names a member of a class (JLS 7.5.3),
        // never one of the recognized top-level annotation classes.
        if self.tree.imports.iter().any(|import| {
            matches!(
                import, ImportItem::StaticNamed { member, .. } if member.as_str() == name
            )
        }) {
            return Some(None);
        }
        let mut paths = self.tree.imports.iter().filter_map(|import| match import {
            ImportItem::Named { path, .. }
                if path.last().is_some_and(|last| last.as_str() == name) =>
            {
                Some(dotted(path))
            }
            _ => None,
        });
        let first = paths.next()?;
        Some((!paths.any(|path| path != first)).then_some(first))
    }

    fn match_in_packages<'a>(
        &self,
        name: &str,
        packages: impl Iterator<Item = &'a str>,
    ) -> PackageMatch<'db> {
        let mut found = None;
        for package in packages {
            let Some(tid) = self
                .lookup(package, name)
                .filter(|&tid| self.accessible(tid))
            else {
                continue;
            };
            if found.is_some_and(|other| other != tid) {
                return PackageMatch::Ambiguous;
            }
            found = Some(tid);
        }
        match found {
            Some(tid) => PackageMatch::One(tid),
            None => PackageMatch::None,
        }
    }

    fn on_demand(&self, name: &str) -> Option<String> {
        let star_packages: Vec<String> = self
            .tree
            .imports
            .iter()
            .filter_map(|import| match import {
                ImportItem::Star { path } => Some(dotted(path)),
                _ => None,
            })
            .collect();
        match self.match_in_packages(
            name,
            star_packages
                .iter()
                .map(String::as_str)
                .chain(std::iter::once("java.lang")),
        ) {
            PackageMatch::One(tid) => return Some(tid.fqn_ref(self.db).display()),
            PackageMatch::Ambiguous => return None,
            PackageMatch::None => {}
        }
        let mut found = None;
        for import in &self.tree.imports {
            let ImportItem::Module { name: module_name } = import else {
                continue;
            };
            let Some(packages) =
                crate::module_import_packages(self.db, self.tree.file, &dotted(module_name))
            else {
                continue;
            };
            match self.match_in_packages(name, packages.iter().map(SmolStr::as_str)) {
                PackageMatch::Ambiguous => return None,
                PackageMatch::One(tid) => {
                    if found.is_some_and(|other| other != tid) {
                        return None;
                    }
                    found = Some(tid);
                }
                PackageMatch::None => {}
            }
        }
        found.map(|tid| tid.fqn_ref(self.db).display())
    }

    fn resolve_unshadowed_qualified(
        &self,
        package: &str,
        first: &str,
        name: &str,
        fqn: &str,
    ) -> Option<ResolvedNullability> {
        let resolved = classify_resolved(fqn)?;
        // Every recognized family is a package, never a member type.
        if self.single_import(first).is_some()
            || self.lookup(&self.package, first).is_some()
            || self.on_demand(first).is_some()
        {
            return None;
        }
        self.lookup(package, name)
            .filter(|&tid| self.accessible(tid))
            .map(|_| resolved)
    }

    fn resolve_unshadowed_simple(&self, name: &str) -> Option<ResolvedNullability> {
        if let Some(import) = self.single_import(name) {
            let fqn = import?;
            let resolved = classify_resolved(&fqn)?;
            let (package, name) = fqn.rsplit_once('.')?;
            return self
                .lookup(package, name)
                .filter(|&tid| self.accessible(tid))
                .map(|_| resolved);
        }
        if let Some(tid) = self.lookup(&self.package, name) {
            return classify_resolved(&tid.fqn_ref(self.db).display());
        }
        let fqn = self.on_demand(name)?;
        classify_resolved(&fqn)
    }

    fn resolve(
        &mut self,
        annotation: &Annotation,
        shadowed: &[Name],
    ) -> Option<ResolvedNullability> {
        let name = annotation.name.as_str();
        if !is_nullability_annotation_name(name) {
            return None;
        }
        if let Some(qualifier) = &annotation.qualifier {
            let first = qualifier.first()?.as_str();
            if shadowed.iter().any(|n| n.as_str() == first) {
                return None;
            }
            let package = dotted(qualifier);
            let fqn = format_smolstr!("{package}.{name}");
            if let Some(&cached) = self.cache.get(&fqn) {
                return cached;
            }
            let resolved = self.resolve_unshadowed_qualified(&package, first, name, &fqn);
            self.cache.insert(fqn, resolved);
            return resolved;
        }
        if shadowed.iter().any(|n| n.as_str() == name) {
            return None;
        }
        if let Some(&cached) = self.cache.get(name) {
            return cached;
        }
        let resolved = self.resolve_unshadowed_simple(name);
        self.cache.insert(SmolStr::new(name), resolved);
        resolved
    }

    fn normalize_class(&mut self, root: &mut ClassItem) {
        self.normalize_scopes(DeclarationScope::Class(root));
    }

    fn normalize_scopes(&mut self, root: DeclarationScope<'_>) {
        let mut pending = vec![(root, Vec::<Name>::new())];
        while let Some((scope, mut shadowed)) = pending.pop() {
            let members = match scope {
                DeclarationScope::Class(class) => {
                    shadowed.extend(class.name.iter().cloned());
                    shadowed.extend(nested_names(&class.members));
                    self.normalize_class_contents(class, &shadowed);
                    &mut *class.members
                }
                DeclarationScope::Body(members) => {
                    shadowed.extend(nested_names(members));
                    self.normalize_members(members, &shadowed);
                    members
                }
            };
            for member in members {
                match member {
                    MemberItem::Nested(nested) => pending.push((
                        DeclarationScope::Class(Arc::make_mut(nested)),
                        shadowed.clone(),
                    )),
                    MemberItem::EnumConstant(constant) if constant.has_body => pending.push((
                        DeclarationScope::Body(&mut constant.body_members),
                        shadowed.clone(),
                    )),
                    _ => {}
                }
            }
        }
    }

    fn normalize_class_contents(&mut self, class: &mut ClassItem, shadowed: &[Name]) {
        for ty in class
            .superclass
            .iter_mut()
            .chain(&mut class.interfaces)
            .chain(&mut class.permits)
        {
            self.normalize_type(ty, &[], shadowed);
        }
        self.normalize_bounds(&mut class.type_params, shadowed);
        self.normalize_params(&mut class.record_components, shadowed);
        self.normalize_members(&mut class.members, shadowed);
        // The implicitly declared field and accessor share the component's
        // type, but do not carry its declaration annotation list.
        let component_type = |name: &Name| {
            class
                .record_components
                .iter()
                .find(|c| &c.name == name)
                .map(|c| &c.type_ref)
        };
        for member in &mut class.members {
            match member {
                MemberItem::Field(field) if field.ast_id == class.ast_id => {
                    if let Some(ty) = component_type(&field.name) {
                        field.type_ref = ty.clone();
                    }
                }
                MemberItem::Method(method) if method.ast_id == class.ast_id => {
                    if let Some(ty) = component_type(&method.name) {
                        method.return_type = Some(ty.clone());
                    }
                }
                _ => {}
            }
        }
    }

    fn normalize_members(&mut self, members: &mut [MemberItem], shadowed: &[Name]) {
        for member in members {
            match member {
                MemberItem::Field(field) => {
                    self.normalize_type(&mut field.type_ref, &field.annotations, shadowed);
                }
                MemberItem::Method(method) => {
                    if let Some(ty) = &mut method.return_type {
                        self.normalize_type(ty, &method.annotations, shadowed);
                    }
                    self.normalize_params(&mut method.params, shadowed);
                    self.normalize_bounds(&mut method.type_params, shadowed);
                    for ty in &mut method.throws {
                        self.normalize_type(ty, &[], shadowed);
                    }
                }
                MemberItem::Constructor(constructor) => {
                    self.normalize_params(&mut constructor.params, shadowed);
                    self.normalize_bounds(&mut constructor.type_params, shadowed);
                    for ty in &mut constructor.throws {
                        self.normalize_type(ty, &[], shadowed);
                    }
                }
                _ => {}
            }
        }
    }

    fn normalize_bounds(&mut self, params: &mut [TypeParam], shadowed: &[Name]) {
        for param in params {
            for bound in &mut param.bounds {
                self.normalize_type(bound, &[], shadowed);
            }
        }
    }

    fn normalize_params(&mut self, params: &mut [ParamItem], shadowed: &[Name]) {
        for param in params {
            self.normalize_type(&mut param.type_ref, &param.annotations, shadowed);
        }
    }

    fn normalize_type(
        &mut self,
        ty: &mut TypeRef,
        declaration_annotations: &[Annotation],
        shadowed: &[Name],
    ) {
        let mut pending = vec![&mut *ty];
        while let Some(ty) = pending.pop() {
            match ty {
                TypeRef::Annotated {
                    annotations,
                    outward,
                    inner,
                } => {
                    if *outward == 0
                        && let Some(resolved) = annotations
                            .iter()
                            .find_map(|ann| self.resolve(ann, shadowed))
                    {
                        set_nullability(inner, resolved.nullability);
                    }
                    pending.push(inner);
                }
                TypeRef::Named {
                    type_args,
                    qualifier_args,
                    ..
                } => {
                    pending.extend(type_args.iter_mut());
                    pending.extend(qualifier_args.iter_mut().flat_map(|args| args.iter_mut()));
                }
                TypeRef::Array { element, .. } | TypeRef::DefinitelyNonNull(element) => {
                    pending.push(element);
                }
                TypeRef::Wildcard {
                    bound: Some((_, bound)),
                } => pending.push(bound),
                TypeRef::Intersection(bounds) => pending.extend(bounds.iter_mut()),
                TypeRef::Function {
                    context,
                    receiver,
                    params,
                    ret,
                    ..
                } => {
                    pending.extend(context.iter_mut());
                    pending.extend(receiver.iter_mut().map(Box::as_mut));
                    pending.extend(params.iter_mut());
                    pending.push(ret);
                }
                _ => {}
            }
        }
        for ann in declaration_annotations {
            if let Some(resolved) = self.resolve(ann, shadowed) {
                apply_declaration_nullability(ty, resolved);
            }
        }
    }
}

fn set_nullability(ty: &mut TypeRef, value: Nullability) {
    match ty.unannotated_mut() {
        TypeRef::Named { nullable, .. }
        | TypeRef::Array { nullable, .. }
        | TypeRef::TypeVariable { nullable, .. }
        | TypeRef::Function { nullable, .. }
            if *nullable == Nullability::Unknown =>
        {
            *nullable = value;
        }
        _ => {}
    }
}

/// Leading declaration annotations use the families' existing array
/// conventions. A type-use annotation on a dimension takes precedence.
fn apply_declaration_nullability(ty: &mut TypeRef, resolved: ResolvedNullability) {
    let value = resolved.nullability;
    if let TypeRef::Array { element, nullable } = ty.unannotated_mut() {
        use NullabilityAnnotationFamily::{JSpecify, Jsr305, OrgAnnotations};
        match resolved.family {
            Some(Jsr305) if *nullable == Nullability::Unknown => *nullable = value,
            Some(JSpecify | OrgAnnotations) => {
                // JLS 9.7.4 and 10.1: leading type-use annotations
                // qualify the element; bracket annotations qualify arrays.
                let mut base = element.as_mut();
                let base = loop {
                    match base.unannotated_mut() {
                        TypeRef::Array { element, .. } => base = element,
                        base => break base,
                    }
                };
                set_nullability(base, value);
            }
            _ => {}
        }
    } else {
        set_nullability(ty, value);
    }
}

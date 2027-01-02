// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class a written type names through its file's imports.
//!
//! A body reads the file's [`FileImportMap`], which resolves every import. A
//! class header can't: the map resolves the members of each static import,
//! which walks class hierarchies, so two files that import a static member of
//! each other would make a header depend on itself. A header reads the
//! imports as written and resolves the one that binds the name it looks for,
//! through the same path walks and tiers.

use std::borrow::Cow;
use std::sync::Arc;

use smallvec::{SmallVec, smallvec};
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_declaration_index::{ClassViewKey, ScopedTypeIndex, TypeScope};
use vlie_declarations_kotlin::{ClassifierLookup, ClassifierScope};
use vlie_item_tree::{FileHeader, ImportItem, Name, PackageName, TypeRef, Visibility};
use vlie_salsa::{Db, FileId, SourceFile, TypeId};

use crate::import_map::{self, FileImportMap, ImportedClass};
use crate::types::{ImportTarget, StarImport, StarImportSource};

/// The imports of a file as it writes them.
pub struct HeaderScope {
    source: SourceFile,
    language: Language,
    header: Arc<FileHeader>,
    unaugmented: bool,
}

impl HeaderScope {
    /// The header of `file`, `None` when no file has the id.
    pub(crate) fn of(db: &dyn Db, file: FileId) -> Option<Self> {
        let source = db.lookup_file(file)?;
        Some(Self {
            source,
            language: source.language(db),
            header: vlie_item_tree::queries::file_header(db, source),
            unaugmented: false,
        })
    }

    pub(crate) fn file(&self) -> FileId {
        self.header.file
    }

    /// The view a header reads other classes in. It is always the declared
    /// one: a JVM projection resolves its own supertypes through headers.
    pub(crate) fn view<'db>(&self, db: &'db dyn Db) -> ClassViewKey<'db> {
        let view = ClassViewKey::of_file(db, self.file()).declared();
        if self.unaugmented {
            view.unaugmented()
        } else {
            view
        }
    }

    pub(crate) fn unaugmented(mut self) -> Self {
        self.unaugmented = true;
        self
    }

    fn index<'db>(&self, db: &'db dyn Db) -> ScopedTypeIndex<'db> {
        let index = ScopedTypeIndex::new(db, self.file());
        if self.unaugmented {
            index.unaugmented()
        } else {
            index
        }
    }

    pub(crate) fn is_kotlin(&self) -> bool {
        self.language.is_kotlin()
    }
}

/// The imports a type name resolves through.
#[derive(Copy, Clone)]
pub enum TypeImports<'a, 'db> {
    Map(&'a FileImportMap<'db>),
    Header(&'a HeaderScope),
}

/// The on-demand imports of a Java file, by the order a name searches them in.
#[derive(Copy, Clone)]
enum Tier {
    /// Those the file writes and the implicit one of `java.lang`, of which
    /// none shadows another (JLS 6.4.1).
    OnDemand,
    /// The packages of module imports, which a type-import-on-demand
    /// shadows.
    Module,
}

impl<'a, 'db> TypeImports<'a, 'db> {
    /// The file whose imports the lookup reads.
    pub(crate) fn file(self) -> FileId {
        match self {
            Self::Map(map) => map.file,
            Self::Header(scope) => scope.file(),
        }
    }

    /// The view the walk through a type's members reads.
    pub(crate) fn view(self, db: &'db dyn Db) -> ClassViewKey<'db> {
        match self {
            Self::Map(map) => ClassViewKey::of_file(db, map.file),
            Self::Header(scope) => scope.view(db),
        }
    }

    /// The language of the importing file.
    pub(crate) fn language(self) -> Language {
        match self {
            Self::Map(map) => map.language,
            Self::Header(scope) => scope.language,
        }
    }

    fn package(self) -> SmolStr {
        match self {
            Self::Map(map) => &map.package,
            Self::Header(scope) => &scope.header.package,
        }
        .as_ref()
        .map(dotted_package)
        .unwrap_or_default()
    }

    /// The types the single imports of a Java file bind to `name`, once each.
    fn single_imports(self, db: &'db dyn Db, name: &str) -> SmallVec<[TypeId<'db>; 1]> {
        let mut found: SmallVec<[TypeId<'db>; 1]> = SmallVec::new();
        let mut add = |class: TypeId<'db>| {
            if !found.contains(&class) {
                found.push(class);
            }
        };
        let scope = match self {
            Self::Map(map) => {
                for target in map.explicit.get(name).into_iter().flatten() {
                    if let ImportTarget::Type(class) = target {
                        add(*class);
                    }
                }
                return found;
            }
            Self::Header(scope) => scope,
        };
        let index = scope.index(db);
        for import in &scope.header.imports {
            match import {
                ImportItem::Named { path, .. } => {
                    if path.last().is_some_and(|last| last.as_str() == name)
                        && let Some(named) =
                            import_map::imported_class(db, path, &index, false).class()
                        && named.binds()
                    {
                        add(named.class);
                    }
                }
                // A member type is a static member too (JLS 7.5.3).
                ImportItem::StaticNamed { path, member, .. } => {
                    if member.as_str() == name
                        && let Some(owner) =
                            import_map::imported_class(db, path, &index, true).class()
                        && owner.is_usable()
                    {
                        let package = self.package();
                        let view = self.view(db);
                        import_map::static_member_types(db, view, owner.class, name, &package)
                            .into_iter()
                            .for_each(&mut add);
                    }
                }
                ImportItem::Star { .. }
                | ImportItem::StaticStar { .. }
                | ImportItem::Module { .. } => {}
            }
        }
        found
    }

    fn on_demand(self, db: &'db dyn Db, tier: Tier) -> Cow<'a, [StarImport<'db>]> {
        let scope = match self {
            Self::Map(map) => {
                return Cow::Borrowed(match tier {
                    Tier::OnDemand => &map.on_demand,
                    Tier::Module => &map.module_on_demand,
                });
            }
            Self::Header(scope) => scope,
        };
        let imports = scope.header.imports.iter();
        let mut found = Vec::new();
        match tier {
            Tier::OnDemand => {
                let index = scope.index(db);
                found.extend(imports.filter_map(|import| {
                    match import {
                        ImportItem::Star { path } => {
                            import_map::star_path(db, path, &index).import(path)
                        }
                        ImportItem::StaticStar { path } => {
                            import_map::imported_class(db, path, &index, true)
                                .class()
                                .filter(ImportedClass::is_usable)
                                .map(|owner| StarImport {
                                    source: StarImportSource::Static(owner.class),
                                })
                        }
                        _ => None,
                    }
                }));
                import_map::append_implicit_imports(
                    scope.language,
                    vlie_salsa::target_platform_of(db, scope.file()),
                    &mut found,
                );
            }
            Tier::Module => {
                for import in imports {
                    if let ImportItem::Module { name, .. } = import {
                        let module = name.iter().map(Name::as_str).collect::<Vec<_>>().join(".");
                        import_map::push_module_packages(db, scope.file(), &module, &mut found);
                    }
                }
                if is_compact_file(db, scope.source) {
                    import_map::push_module_packages(db, scope.file(), "java.base", &mut found);
                }
            }
        }
        Cow::Owned(found)
    }
}

/// Whether `file` is a compact compilation unit. The answer rarely changes,
/// so what reads it stays valid across edits to the file's declarations.
#[salsa::tracked(returns(copy))]
fn is_compact_file(db: &dyn Db, file: SourceFile) -> bool {
    import_map::is_compact_unit(vlie_item_tree::queries::item_tree(db, file))
}

fn dotted_package(package: &PackageName) -> SmolStr {
    let segments: Vec<&str> = package.segments().iter().map(Name::as_str).collect();
    SmolStr::from(segments.join("."))
}

/// Resolve a `TypeRef` to a `TypeId` using the file import map and workspace index.
///
/// A name resolves to its class and a function type to the `FunctionN` it is.
/// All other variants (primitives, arrays, wildcards) return `None` — these need type
/// inference to produce a `TypeId`.
pub fn resolve_type_ref_to_id<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    class_named_in_file(db, TypeImports::Map(file_import_map), type_ref)
}

/// The class `type_ref` names through `imports`, outside any class of the
/// file.
pub(crate) fn class_named_in_file<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    let file = imports.file();
    if imports.language().is_kotlin() {
        let written = TypeScope::in_classes(db, file, &[]);
        return kotlin_class_named(db, imports, written, type_ref);
    }
    let TypeRef::Named {
        qualifier, name, ..
    } = type_ref.unannotated()
    else {
        return None;
    };
    if name.as_str().is_empty() {
        return None;
    }
    let Some((head, rest)) = qualifier.split_first() else {
        return simple_class(db, imports, name.as_str());
    };
    // A type in scope obscures a package of its name (JLS 6.4.2), so the
    // first segment is a package only when it names no type, and a member the
    // type lacks names nothing.
    if let Some(start) = simple_class(db, imports, head.as_str()) {
        let view = imports.view(db);
        return rest.iter().chain([name]).try_fold(start, |owner, segment| {
            crate::resolve_nested_type_in(db, view, owner, segment.as_str()).type_id()
        });
    }
    class_at_path(db, imports.view(db), file, qualifier, name)
}

/// The class the Kotlin type `ty` names where `written` places it, a typealias
/// standing for its class.
pub(crate) fn kotlin_class_named<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    fn resolve<'db>(
        db: &'db dyn Db,
        imports: TypeImports<'_, 'db>,
        written: TypeScope<'_, 'db>,
        ty: &TypeRef,
        depth: usize,
    ) -> Option<TypeId<'db>> {
        kotlin_class_named_with_args(db, imports, written, ty, depth, &|arg, next_depth| {
            resolve(db, imports, written, arg, next_depth)
        })
    }
    resolve(db, imports, written, ty, 0)
}

/// [`kotlin_class_named`] at `depth` typealiases, with `resolve_arg` to
/// resolve the type argument that a typealias such as `typealias Id<X> = X`
/// stands for. A caller that searches scopes of its own first passes the
/// lookup that does.
pub(crate) fn kotlin_class_named_with_args<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
    depth: usize,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    if depth > vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_DEPTH {
        return None;
    }
    if let Some(TypeRef::Named { name, .. }) = ty.function_class() {
        return vlie_declaration_index::kotlin_builtin_type_id_from(
            db,
            written.file,
            name.as_str(),
        );
    }
    let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = ty.unannotated()
    else {
        return None;
    };
    let custom_imports = match imports {
        TypeImports::Map(map) => map.custom_imports.as_deref(),
        TypeImports::Header(_) => None,
    };
    let scope = ClassifierScope {
        file: written.file,
        enclosing: written.enclosing,
        type_params: &[],
        header: written.header,
        type_parameters: written.type_parameters,
    };
    match vlie_declarations_kotlin::resolve_kotlin_classifier_with_imports(
        db,
        scope,
        custom_imports,
        qualifier,
        name,
    ) {
        ClassifierLookup::Class { type_id, .. } => Some(type_id),
        ClassifierLookup::Alias(loc) => {
            resolved_alias_loc_class(db, imports, loc, type_args, depth + 1, resolve_arg)
        }
        ClassifierLookup::Ambiguous
        | ClassifierLookup::Unresolved
        | ClassifierLookup::LexicalTypeParam { .. }
        | ClassifierLookup::EnclosingTypeParam { .. } => None,
    }
}

/// Resolve the nominal class [`TypeId`] denoted by the expanded Kotlin
/// typealias `loc` applied to `use_args`, preserving the declaring view's
/// resolved class identity instead of re-resolving projected text in the use
/// site's view.
pub fn resolved_alias_loc_class<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    loc: vlie_declaration_index::TypeAliasLoc<'db>,
    use_args: &[TypeRef],
    depth: usize,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    if depth > vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_DEPTH {
        return None;
    }
    let expanded = vlie_declarations_kotlin::expanded_alias_decl(db, imports.file(), loc)?;
    resolved_expanded_type_class(
        db,
        imports,
        expanded.body.as_ref(),
        use_args,
        depth,
        resolve_arg,
    )
}

fn resolved_expanded_type_class<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    ty: &vlie_declarations_kotlin::ExpandedAliasType<'db>,
    use_args: &[TypeRef],
    depth: usize,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    match ty {
        vlie_declarations_kotlin::ExpandedAliasType::Class { type_id, .. } => Some(*type_id),
        vlie_declarations_kotlin::ExpandedAliasType::Function(func) => {
            let arity =
                func.context.len() + usize::from(func.receiver.is_some()) + func.params.len();
            let prefix = if func.suspend {
                "SuspendFunction"
            } else {
                "Function"
            };
            let name = format_smolstr!("{prefix}{arity}");
            vlie_declaration_index::kotlin_builtin_type_id_from(db, imports.file(), &name)
        }
        vlie_declarations_kotlin::ExpandedAliasType::DefinitelyNonNull(inner) => {
            resolved_expanded_type_class(db, imports, inner.as_ref(), use_args, depth, resolve_arg)
        }
        vlie_declarations_kotlin::ExpandedAliasType::AliasParam { index, .. } => {
            let arg = use_args.get(usize::from(*index))?;
            resolve_arg(arg, depth + 1)
        }
        vlie_declarations_kotlin::ExpandedAliasType::EnclosingTypeParam { .. }
        | vlie_declarations_kotlin::ExpandedAliasType::Array { .. }
        | vlie_declarations_kotlin::ExpandedAliasType::Primitive(_)
        | vlie_declarations_kotlin::ExpandedAliasType::Error(_) => None,
    }
}

/// The class an expanded typealias's type is. An alias names every class it
/// resolved by its qualified name, so no import and no other alias of `file`
/// takes part.
pub fn aliased_class<'db>(db: &'db dyn Db, file: FileId, aliased: &TypeRef) -> Option<TypeId<'db>> {
    if let Some(TypeRef::Named { name, .. }) = aliased.function_class() {
        return vlie_declaration_index::kotlin_builtin_type_id_from(db, file, name.as_str());
    }
    let TypeRef::Named {
        qualifier, name, ..
    } = aliased.unannotated()
    else {
        return None;
    };
    class_at_path(
        db,
        ClassViewKey::of_file(db, file).declared(),
        file,
        qualifier,
        name,
    )
}

/// The class of the fully qualified name `qualifier.name`: a package, a
/// top-level type of it, then a chain of member types.
fn class_at_path<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: FileId,
    qualifier: &[Name],
    name: &Name,
) -> Option<TypeId<'db>> {
    let package: Vec<&str> = qualifier.iter().map(Name::as_str).collect();
    let package = package.join(".");
    vlie_declaration_index::resolve_type_id_from(db, file, &package, name.as_str())
        .or_else(|| {
            let path: Vec<Name> = qualifier.iter().chain([name]).cloned().collect();
            import_map::resolve_nested_type_path(db, view.declared(), &path, file)
        })
        // Without the standard library its core types are modeled.
        .or_else(|| {
            vlie_declaration_index::kotlin_builtin_type_id_from(db, file, name.as_str())
                .filter(|class| class.fqn(db).package == package)
        })
}

/// The class the Java simple name `name` names through `imports`. Two
/// different ones leave the name unresolved, and the use reports `J06003`.
fn simple_class<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    match visible_types(db, imports, name).as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

/// Every type the imports of the Java file `file_import_map` maps make
/// visible under the simple name `name_str`, once each.
///
/// Those its single imports bind shadow a type of its package, which shadows
/// the accessible ones its on-demand imports bring in, the implicit
/// `java.lang` among them, and those shadow the ones of its module imports
/// (JLS 6.4.1). Two different types make a use of the name ambiguous.
pub fn on_demand_types<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    name_str: &str,
) -> SmallVec<[TypeId<'db>; 1]> {
    visible_types(db, TypeImports::Map(file_import_map), name_str)
}

fn visible_types<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    name: &str,
) -> SmallVec<[TypeId<'db>; 1]> {
    let single = imports.single_imports(db, name);
    if !single.is_empty() {
        return single;
    }
    let package = imports.package();
    if let Some(class) =
        vlie_declaration_index::resolve_type_id_from(db, imports.file(), &package, name)
    {
        return smallvec![class];
    }
    let found = search_tier(db, imports, Tier::OnDemand, name);
    if found.is_empty() {
        return search_tier(db, imports, Tier::Module, name);
    }
    found
}

/// The types the on-demand imports of `tier` bring in under `name`, once
/// each.
fn search_tier<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    tier: Tier,
    name: &str,
) -> SmallVec<[TypeId<'db>; 1]> {
    let mut found: SmallVec<[TypeId<'db>; 1]> = SmallVec::new();
    let stars = imports.on_demand(db, tier);
    let file = imports.file();
    let view = imports.view(db);
    let package = imports.package();
    for star in stars.iter() {
        let classes: SmallVec<[TypeId<'db>; 1]> = match &star.source {
            StarImportSource::Package(package) => vlie_declaration_index::resolve_type_id_from(
                db,
                file,
                &dotted_package(package),
                name,
            )
            .into_iter()
            .collect(),
            // `import Owner.*` brings in the member types `Owner` declares
            // (JLS 7.5.2), and `import static Owner.*` every static member
            // `Owner` declares or inherits, member types among them (JLS
            // 7.5.4).
            StarImportSource::Type(owner) => {
                vlie_declaration_index::declared_nested_type_id_in(db, view, *owner, name)
                    .into_iter()
                    .collect()
            }
            StarImportSource::Static(owner) => {
                import_map::static_member_types(db, view, *owner, name, &package)
            }
            StarImportSource::Alias(_) => SmallVec::new(),
        };
        // JLS 7.5.2: an on-demand import introduces only the accessible
        // types. A package-private type of another package (the JDK-internal
        // `java.io.FileSystem`) must not shadow the one a later import
        // supplies (`java.nio.file.FileSystem`).
        for class in classes {
            if !found.contains(&class) && is_java_importable_type(db, view, class, &package) {
                found.push(class);
            }
        }
    }
    found
}

/// Whether a Java on-demand or module import in `package` brings in `class`
/// (JLS 7.5.2, 7.5.4, 7.5.5, 6.6.1, 6.6.2).
pub fn is_java_importable_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    package: &str,
) -> bool {
    let visibility = java_type_visibility(db, view, class);
    crate::resolve::java_import_reaches(db, class, visibility, package)
}

/// The visibility Java code sees `class` with.
///
/// It is what the class's own declaration says, so this lookup stays off a
/// Kotlin file's JVM projection, whose own supertypes resolve through it. An
/// `internal` class of Kotlin stays [`Visibility::Internal`], which its class
/// file gives as `public`, and kotlinc gives a `private` top-level one
/// package access.
pub(crate) fn java_type_visibility<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Visibility {
    match vlie_declaration_index::type_decl_in(db, view.declared(), class).visibility(db) {
        Visibility::Private if class.fqn(db).class_path.len() == 1 => Visibility::PackagePrivate,
        visibility => visibility,
    }
}

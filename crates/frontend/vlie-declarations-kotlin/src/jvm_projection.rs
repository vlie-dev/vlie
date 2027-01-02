// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JVM projection of a Kotlin source file (ADR-0417, ADR-0679): its
//! declarations as the Kotlin compiler's class files show them, which is how
//! Java reads them.
//!
//! The projected tree keeps the Kotlin file's items in their order and each
//! class member at its slot, so a source class has one `ItemLoc` in both
//! views and a method keeps its member index. What kotlinc adds, a setter, a
//! static copy, an overload, a constructor or a static field, is appended
//! after a class's Kotlin members, and the file facade after the file's items;
//! each appended member records the Kotlin declaration it comes from. A slot
//! whose Kotlin member has no JVM member of its own, such as a companion's
//! `@JvmField`, which lives on the outer class, holds an initializer, which
//! no name finds.

mod class;
mod members;
mod properties;
mod types;
mod value_classes;
mod wildcards;

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::KotlinVersion;
use vlie_salsa::{Db, SourceFile};

use crate::override_visibility::{Overriding, VisibilityPair};
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{FileAstId, Item, ItemTree, MemberItem, Name, TypeParam};
use vlie_item_tree::jvm_names;

use self::types::TypeMapper;
pub(crate) use self::types::{
    default_import, kotlin_primitive, primitive_array, primitive_wrapper,
};
use self::value_classes::Classifiers;
use self::wildcards::WildcardPolicy;

pub use vlie_declaration_index::KotlinDecl;

/// A projected member that sits at no Kotlin slot, with the declaration it
/// comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AppendedMember {
    class: ItemLoc,
    member_index: u32,
    kotlin: KotlinDecl,
}

/// A Kotlin file's JVM projection: the projected tree and where each
/// appended member comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JvmProjection {
    /// The file's declarations as Java sees them.
    pub tree: Arc<ItemTree>,
    /// Normalized module name of the owning Kotlin compilation, when known.
    pub module_name: Option<SmolStr>,
    appended: Box<[AppendedMember]>,
    names: FxHashMap<FileAstId, Vec<jvm_names::JvmName>>,
}

impl JvmProjection {
    /// JVM spellings computed while projecting this source declaration.
    pub fn member_names(&self, ast_id: FileAstId) -> Option<&[jvm_names::JvmName]> {
        self.names.get(&ast_id).map(Vec::as_slice)
    }

    /// The Kotlin declaration the member at `member_index` of the projected
    /// class at `class` comes from: the member at the same slot of the same
    /// class unless kotlinc added it.
    pub fn kotlin_decl(&self, class: &ItemLoc, member_index: u32) -> KotlinDecl {
        self.appended
            .binary_search_by(|a| (&a.class, a.member_index).cmp(&(class, member_index)))
            .ok()
            .map(|at| self.appended[at].kotlin.clone())
            .unwrap_or_else(|| KotlinDecl {
                loc: class.clone(),
                member_index: Some(member_index),
            })
    }
}

/// The JVM projection of the Kotlin file `file`; a Java file's is its own
/// tree, because Java declares what javac reads.
#[salsa::tracked(returns(ref))]
pub fn jvm_projection(db: &dyn Db, file: SourceFile) -> JvmProjection {
    if !matches!(
        file.language(db),
        vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
    ) {
        return JvmProjection {
            tree: vlie_item_tree::queries::item_tree(db, file).clone(),
            module_name: None,
            appended: Box::new([]),
            names: FxHashMap::default(),
        };
    }
    let tree = vlie_declaration_index::source_declarations(db, file);
    let facade = vlie_declaration_index::decl_queries::source_facade_name(db, file);
    let file_id = file.file_id(db);
    let inherited = |class: &ItemLoc, overriding: &Overriding<'_>| {
        crate::override_visibility::inherited_visibility(db, file_id, tree, class, overriding)
    };
    let boxed = |class: &ItemLoc, overriding: &Overriding<'_>| {
        crate::override_visibility::overrides_another_result(db, file_id, tree, class, overriding)
    };
    let expected =
        |decl: FileAstId| vlie_item_tree::expect_actual::expected_defaults(db, file_id, decl);
    let options = vlie_salsa::kotlinc_options_of(db, file_id);
    let module = options.as_ref().and_then(|o| o.module_name.as_deref());
    // `-jvm-default` has kept an interface's function bodies in the interface
    // since Kotlin 2.2 unless it says otherwise.
    let default_methods = match options.as_ref().and_then(|o| o.jvm_default.as_deref()) {
        Some(mode) => mode != "disable",
        None => vlie_salsa::resolve_target_versions(db, file_id).kotlin >= KotlinVersion::V2_2,
    };
    project(
        tree,
        facade.as_deref(),
        Projector {
            module: module
                .filter(|m| !m.is_empty())
                .map(jvm_names::normalize_module_name),
            inherited: &inherited,
            boxed: &boxed,
            expected: &expected,
            default_methods,
            types: TypeMapper {
                classifiers: Classifiers::new(db, file, tree),
            },
            package: tree
                .package
                .as_ref()
                .map(|p| p.segments().to_vec())
                .unwrap_or_default(),
            appended: Vec::new(),
            names: FxHashMap::default(),
            wildcards: None,
            class_scope: Vec::new(),
            in_header: false,
            type_params: Vec::new(),
        },
    )
}

/// The independently inherited visibilities of the override given, a member
/// of the class at the location given.
type InheritedVisibility<'a> = &'a dyn Fn(&ItemLoc, &Overriding<'_>) -> VisibilityPair;

/// Whether the override given returns an object in place of a primitive.
type BoxedResult<'a> = &'a dyn Fn(&ItemLoc, &Overriding<'_>) -> bool;

/// Which parameters of the `actual` function, or of the primary constructor of
/// the `actual` class, given its `expect` declaration gives a default.
type ExpectedDefaults<'a> = &'a dyn Fn(FileAstId) -> Option<Vec<bool>>;

/// The projection of `tree`, a Kotlin file's item tree, whose facade class
/// is named `facade` when it has one, through `projector`.
fn project(tree: &ItemTree, facade: Option<&str>, mut projector: Projector<'_>) -> JvmProjection {
    let mut items: Vec<Item> = tree
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| match item {
            Item::Class(class) => {
                let loc = ItemLoc::top_level(index as u32);
                let path = class.name.iter().cloned().collect::<Vec<_>>();
                Item::Class(Arc::new(projector.class(class, None, &loc, &path).0))
            }
            other => other.clone(),
        })
        .collect();
    if let Some(name) = facade {
        let loc = ItemLoc::top_level(items.len() as u32);
        items.push(Item::Class(Arc::new(projector.facade(tree, name, &loc))));
    }
    JvmProjection {
        tree: Arc::new(ItemTree {
            file: tree.file,
            items: items.into_boxed_slice(),
            imports: tree.imports.clone(),
            package: tree.package.clone(),
            file_annotations: tree.file_annotations.clone(),
        }),
        module_name: projector.module,
        names: projector.names,
        appended: {
            let mut appended = projector.appended;
            appended.sort_by(|a, b| (&a.class, a.member_index).cmp(&(&b.class, b.member_index)));
            appended.into_boxed_slice()
        },
    }
}

struct Projector<'a> {
    module: Option<SmolStr>,
    names: FxHashMap<FileAstId, Vec<jvm_names::JvmName>>,
    /// The visibility of an override that writes none.
    inherited: InheritedVisibility<'a>,
    boxed: BoxedResult<'a>,
    expected: ExpectedDefaults<'a>,
    /// Whether an interface holds the bodies of its functions.
    default_methods: bool,
    types: TypeMapper<'a>,
    package: Vec<Name>,
    appended: Vec<AppendedMember>,
    /// What `@JvmSuppressWildcards` on a class around the member says.
    wildcards: Option<WildcardPolicy>,
    class_scope: Vec<Name>,
    in_header: bool,
    /// The type parameters in scope, innermost last.
    type_params: Vec<TypeParam>,
}

/// The members a class projection builds: its slots, then what it appends,
/// each appended member with its Kotlin declaration.
struct Members {
    slots: Vec<MemberItem>,
    appended: Vec<(MemberItem, KotlinDecl)>,
}

impl Members {
    fn append(&mut self, member: MemberItem, kotlin: KotlinDecl) {
        self.appended.push((member, kotlin));
    }
}

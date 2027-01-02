// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The adapter between the item tree and extension hosts (SPC-0330).
//!
//! [`java_declarations`] gives a Java file's item tree with the members each
//! enabled plugin adds appended to each class after its own, nested classes
//! included, so a source member keeps its index (ADR-0679's slot rule) and
//! every reader of a Java class sees the members through `vlie-declaration-index`'s
//! accessors. A plugin reads one class as [`vlie_extension_abi::ClassDecl`],
//! made here from the file's own tree, and returns members this module
//! checks and converts back. Kotlin compiler-generated declarations are
//! supplied by the declared source view.

use std::sync::Arc;

use smol_str::SmolStr;
pub use vlie_extension_abi::LocalKind;
use vlie_salsa::{Db, SourceFile};
use vlie_type_model::constant::Constant;

use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{ClassKind, FileAstId, Item, ItemTree, MemberItem, TypeRef};

mod apply;
/// Extension configuration and written names.
pub mod config;
mod convert;
mod host;
#[cfg(feature = "test-utils")]
pub use host::{prefilter_counters, reset_prefilter_counters};

pub use config::{
    WrittenNames, extension_config, extension_helpers, extension_local_types,
    extension_sneaky_throws_annotations, extension_stripped_elements,
};

use apply::{Extended, extend_class};
use config::file_context;
use host::{enabled_extensions, plugin_outputs};

/// A member a plugin appended, with what made it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SyntheticMember {
    /// The class it was appended to.
    pub class: ItemLoc,
    /// Its index among the class's members.
    pub member_index: u32,
    /// The extension that added it.
    pub extension: SmolStr,
    /// The declaration that caused it: a field's, or the class's.
    pub cause: FileAstId,
    /// For a constructor, the fields it assigns, when the plugin names them
    /// (ADR-0694).
    pub constructor_init: Option<PluginConstructorInit>,
    /// For a `static` `final` field, the constant value the plugin gives it,
    /// which makes it a constant variable (ADR-0701, JLS 4.12.4).
    pub constant: Option<Constant>,
}

/// What a plugin member carries besides its item-tree declaration.
#[derive(Default)]
struct MemberExtras {
    /// For a constructor, the fields it assigns (ADR-0694).
    constructor_init: Option<PluginConstructorInit>,
    /// For a field, its constant value (ADR-0701).
    constant: Option<Constant>,
    /// For a nested class, its plugin members' own, in their order.
    members: Vec<MemberExtras>,
}

/// What a constructor a plugin adds does to its class's fields, which the
/// flow check runs as the constructor's body (ADR-0694, REQ-1509).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PluginConstructorInit {
    /// The names of the class's fields it assigns.
    pub assigns: Box<[SmolStr]>,
    /// The index, among its cause's annotations, of the one that made it,
    /// where its definite-assignment errors are reported, or `None` for the
    /// cause's declaration.
    pub origin: Option<u32>,
}

/// A plugin that failed on a class, which got none of its members
/// (REQ-1448).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExtensionFailure {
    /// The class's declaration.
    pub class: FileAstId,
    /// The class's name, for the message.
    pub class_name: SmolStr,
    /// The failing extension's identifier.
    pub extension: SmolStr,
    /// Description of why the extension failed.
    pub message: String,
}

/// A fact a plugin stated about a class, for the stage that applies it
/// (ADR-0687). Its types are written types, which that stage resolves in
/// the class's scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClassFact {
    /// The body of the method or constructor at `slot` may throw `types`,
    /// or any checked exception when it is empty.
    SneakyThrows { slot: u32, types: Box<[TypeRef]> },
    /// The public static methods of `types` serve as instance methods of
    /// their first parameter in the class's bodies, before the receiver's
    /// own when `suppress_base_methods`.
    ExtensionMethods {
        types: Box<[TypeRef]>,
        suppress_base_methods: bool,
    },
    /// Report `message` at each local of the class's bodies whose written
    /// type means `name`, and at each annotation meaning `name` on a local
    /// variable, local class or parameter there (ADR-0688).
    ReportUses {
        name: SmolStr,
        message: String,
        error: bool,
    },
    /// The class has the public methods of `types`, or of the field's type
    /// when it is empty, less those `excludes` declare and `Object`'s.
    Delegate {
        field_slot: u32,
        types: Box<[TypeRef]>,
        excludes: Box<[TypeRef]>,
    },
    /// A plugin's `modify` gave the field at `field_slot` another type, as
    /// `@Getter(lazy = true)` makes it the holder of its value, so the
    /// written initializer no longer runs as the field's own. The extension
    /// layer states it itself beside every such `modify`.
    RetypedField { field_slot: u32 },
}

/// A [`ClassFact`] with the class it is about and the plugin that stated it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionFact {
    /// Location of the class within the file.
    pub class: ItemLoc,
    /// The class's declaration, which a reader holding a class's source
    /// location rather than its position finds it by.
    pub class_id: FileAstId,
    /// The extension that stated the fact.
    pub extension: SmolStr,
    /// The fact stated about the class.
    pub fact: ClassFact,
}

/// A diagnostic a plugin reported, J33059 or J33060 (REQ-1487, REQ-1488).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExtensionReport {
    /// The declaration it is reported at: a member's, or the class's.
    pub at: FileAstId,
    /// The index of the component it is about, where `at` is the record
    /// whose header declares that component, which has no ID of its own.
    pub component: Option<u32>,
    /// The index, among the annotations of that declaration or component, of
    /// the one it is reported at, or `None` for the declaration itself
    /// (ADR-0688).
    pub annotation: Option<u32>,
    /// The extension that produced the diagnostic.
    pub extension: SmolStr,
    /// The diagnostic message.
    pub message: String,
    /// An error rather than a warning.
    pub error: bool,
}

/// A Java file's declarations with its plugins' members appended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaDeclarations {
    /// The file's item tree, extended.
    pub tree: Arc<ItemTree>,
    synthetic: Box<[SyntheticMember]>,
    failures: Box<[ExtensionFailure]>,
    facts: Box<[ExtensionFact]>,
    reports: Box<[ExtensionReport]>,
}

impl JavaDeclarations {
    /// The facts plugins stated about the class at `class`.
    pub fn facts_of(&self, class: &ItemLoc) -> impl Iterator<Item = &ClassFact> {
        let class = class.clone();
        self.facts
            .iter()
            .filter(move |f| f.class == class)
            .map(|f| &f.fact)
    }

    /// Every fact a plugin stated about a class of the file.
    pub fn facts(&self) -> &[ExtensionFact] {
        &self.facts
    }

    /// Every diagnostic a plugin reported on a class of the file.
    pub fn reports(&self) -> &[ExtensionReport] {
        &self.reports
    }

    /// The member a plugin appended at `member_index` of the class at
    /// `class`, or `None` for a member the source declares.
    pub fn synthetic(&self, class: &ItemLoc, member_index: u32) -> Option<&SyntheticMember> {
        self.synthetic
            .binary_search_by(|s| (&s.class, s.member_index).cmp(&(class, member_index)))
            .ok()
            .map(|at| &self.synthetic[at])
    }

    /// Every appended member, ordered by its class's location and then its
    /// member index, which is the file's nesting order and not the order the
    /// plugins appended them in.
    pub fn synthetic_members(&self) -> &[SyntheticMember] {
        &self.synthetic
    }

    /// Every plugin that failed on a class of the file.
    pub fn failures(&self) -> &[ExtensionFailure] {
        &self.failures
    }
}

/// The item tree holding `file`'s declarations as every reader of a source
/// class takes them: a Java file with its plugins' members appended, or a
/// Kotlin file with its compiler-generated declarations appended.
pub fn source_declarations(db: &dyn Db, file: SourceFile) -> &Arc<ItemTree> {
    if file.language(db) == vlie_salsa::Language::Java {
        &java_declarations(db, file).tree
    } else {
        crate::serialization::kotlin_declarations(db, file)
    }
}

/// Whether the Java class at `loc` of `file` has the default constructor
/// JLS 8.8.9 gives a class that declares none: a class, not an interface,
/// an enum, whose constructor javac makes in its own way, or a record, whose
/// canonical constructor is implicit. It reads the declarations every reader
/// takes, so a class whose only constructors a plugin adds has none
/// (REQ-1491).
pub fn has_default_constructor(db: &dyn Db, file: SourceFile, loc: &ItemLoc) -> bool {
    vlie_declaration_index::navigate_class_item(source_declarations(db, file), loc).is_some_and(
        |class| {
            class.kind == ClassKind::Class
                && !class
                    .members
                    .iter()
                    .any(|m| matches!(m, MemberItem::Constructor(_)))
        },
    )
}

/// `file`'s declarations with each enabled plugin's members appended to
/// each class after its own (ADR-0686).
#[salsa::tracked(returns(ref))]
pub fn java_declarations(db: &dyn Db, file: SourceFile) -> JavaDeclarations {
    let base = vlie_declaration_index::source_nullability::normalized_java_declarations(db, file);
    let enabled = enabled_extensions(db, file);
    let unchanged = || JavaDeclarations {
        tree: base.clone(),
        synthetic: Box::default(),
        failures: Box::default(),
        facts: Box::default(),
        reports: Box::default(),
    };
    if enabled.is_empty() {
        return unchanged();
    }
    let extensions: Vec<_> = enabled
        .iter()
        .map(|id| {
            (
                id,
                plugin_outputs(db, file, vlie_salsa::Name::new(db, id.clone())),
            )
        })
        .collect();
    if extensions.iter().all(|(_, outputs)| outputs.is_empty()) {
        return unchanged();
    }
    let file_context = file_context(db, file, base);
    let mut tree = (**base).clone();
    let mut out = Extended::default();
    let mut items: Vec<Item> = tree.items.into_vec();
    for (index, item) in items.iter_mut().enumerate() {
        if let Item::Class(class) = item {
            extend_class(
                class,
                &ItemLoc::top_level(index as u32),
                &extensions,
                &file_context,
                &mut out,
            );
        }
    }
    tree.items = items.into_boxed_slice();
    // A modifier change leaves no record of its own, so compare the trees.
    if out.synthetic.is_empty()
        && out.failures.is_empty()
        && out.facts.is_empty()
        && out.reports.is_empty()
        && tree == **base
    {
        return unchanged();
    }
    JavaDeclarations {
        tree: Arc::new(tree),
        synthetic: {
            let mut synthetic = out.synthetic;
            synthetic.sort_by(|a, b| (&a.class, a.member_index).cmp(&(&b.class, b.member_index)));
            synthetic.into_boxed_slice()
        },
        failures: out.failures.into_boxed_slice(),
        facts: out.facts.into_boxed_slice(),
        reports: out.reports.into_boxed_slice(),
    }
}

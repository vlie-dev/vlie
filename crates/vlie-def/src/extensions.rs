// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The adapter between the item tree and the Starlark extensions' processor
//! plugins (ADR-0686, SPC-0330).
//!
//! [`java_declarations`] gives a Java file's item tree with the members each
//! enabled plugin adds appended to each class after its own, nested classes
//! included, so a source member keeps its index (ADR-0679's slot rule) and
//! every reader of a Java class sees the members through `vlie-def`'s
//! accessors. A plugin reads one class as [`vlie_ext_abi::ClassDecl`],
//! made here from the file's own tree, and returns members this module
//! checks and converts back. A Kotlin file is never extended.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use smol_str::SmolStr;
pub use vlie_ext_abi::LocalKind;
use vlie_ext_abi::{self as api, Member};
use vlie_salsa::{Db, ExtensionSource, SourceFile};
use vlie_starlark::{Budget, CallError, Extension};
use vlie_types::constant::Constant;

use crate::decl_provider::ItemLoc;
use crate::decl_queries::{ClassViewKey, archives_in, class_copy_named, workspace_type_index};
use crate::item_tree::{
    Annotation, AnnotationArgument, ClassItem, ClassKind, ConstructorItem, EnumConstantItem,
    FieldItem, FileAstId, FunctionItem, ImportItem, Item, ItemTree, MemberItem, Modifiers, Name,
    Nullability, ParamItem, PrimitiveType, TypeParam, TypeRef, Variance, Visibility, WildcardBound,
};
use crate::queries::item_tree;

/// The service a processor provides.
const PROCESSOR_SERVICE: &str = "javax.annotation.processing.Processor";

/// A loaded extension: a bundled one lives for the process.
enum Loaded {
    Bundled(&'static Extension),
    Owned(Arc<Extension>),
}

impl std::ops::Deref for Loaded {
    type Target = Extension;
    fn deref(&self) -> &Extension {
        match self {
            Loaded::Bundled(e) => e,
            Loaded::Owned(e) => e,
        }
    }
}

/// The extensions the database's [`vlie_salsa::ExtensionSet`] holds,
/// compiled once per revision of their sources.
struct LoadedExtensions {
    /// The sources they were compiled from, `None` for the bundled set an
    /// unset input stands for. Equality compares these alone, which is
    /// exact: the same text compiles to the same plugin.
    sources: Option<Arc<[ExtensionSource]>>,
    extensions: Vec<Loaded>,
}

impl PartialEq for LoadedExtensions {
    fn eq(&self, other: &Self) -> bool {
        self.sources == other.sources
    }
}

impl Eq for LoadedExtensions {}

impl std::fmt::Debug for LoadedExtensions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.extensions.iter().map(|e| e.name()))
            .finish()
    }
}

#[salsa::tracked(returns(ref))]
fn loaded_extensions(db: &dyn Db) -> LoadedExtensions {
    let Some(set) = db.extension_set() else {
        return LoadedExtensions {
            sources: None,
            extensions: vlie_starlark::bundled()
                .iter()
                .map(Loaded::Bundled)
                .collect(),
        };
    };
    let sources = set.sources(db).clone();
    let extensions = sources
        .iter()
        .filter_map(
            |source| match Extension::from_files(&source.manifest, &source.entry) {
                Ok(extension) => Some(Loaded::Owned(Arc::new(extension))),
                Err(e) => {
                    tracing::warn!("extension {:?} wasn't loaded: {e}", source.origin);
                    None
                }
            },
        )
        .collect();
    LoadedExtensions {
        sources: Some(sources),
        extensions,
    }
}

/// Whether `file`'s compilation runs the annotation processor `processor`:
/// it doesn't pass `-proc:none`, a `-processor` list names it when one is
/// given, and its processor path, or its class path when it has none, lists
/// it among the processor service's providers (REQ-1446).
fn processor_runs(db: &dyn Db, file: SourceFile, processor: &str) -> bool {
    let file_id = file.file_id(db);
    let javac = vlie_salsa::javac_options_of(db, file_id);
    if javac.proc.as_deref() == Some("none") || javac.processor_module_path {
        return false;
    }
    if let Some(named) = &javac.processors
        && !named.iter().any(|n| n == processor)
    {
        return false;
    }
    let lists_it = |jar: vlie_salsa::JarId<'_>| {
        vlie_stubs::service_providers(db, jar, PROCESSOR_SERVICE)
            .iter()
            .any(|p| p == processor)
    };
    if let Some(path) = &javac.processor_path {
        // An entry the build makes, such as another project's processor,
        // may be missing when Vlie reads the path; it can't stop an
        // archive that was read from holding the processor.
        let Some(options) = db.compiler_options() else {
            return false;
        };
        return options
            .processor_archives(db)
            .iter()
            .filter(|entry| path.contains(&entry.path))
            .any(|entry| lists_it(entry.jar_id(db)));
    }
    let Some(classpath) = db.classpath() else {
        return false;
    };
    let jars = classpath.jars(db);
    archives_in(db, ClassViewKey::of_file(db, file_id))
        .into_iter()
        .filter_map(|index| jars.get(index as usize))
        .any(|entry| lists_it(entry.jar_id(db)))
}

/// The indices, into the loaded extensions, of those that run on `file`.
#[salsa::tracked(returns(ref))]
fn enabled_extensions(db: &dyn Db, file: SourceFile) -> Box<[u32]> {
    if file.language(db) != vlie_salsa::Language::Java {
        return Box::default();
    }
    let set = db.extension_set();
    let listed = |id: &str, enable: bool| {
        set.is_some_and(|set| {
            let list = if enable {
                set.enable(db)
            } else {
                set.disable(db)
            };
            list.iter().any(|n| n == id)
        })
    };
    loaded_extensions(db)
        .extensions
        .iter()
        .enumerate()
        .filter(|(_, ext)| {
            let id = ext.name();
            if listed(id, false) {
                return false;
            }
            if listed(id, true) {
                return true;
            }
            match ext.processor() {
                Some(processor) => processor_runs(db, file, processor),
                None => true,
            }
        })
        .map(|(index, _)| index as u32)
        .collect()
}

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
    pub extension: SmolStr,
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
    pub class: ItemLoc,
    /// The class's declaration, which a reader holding a class's source
    /// location rather than its position finds it by.
    pub class_id: FileAstId,
    pub extension: SmolStr,
    pub fact: ClassFact,
}

/// A diagnostic a plugin reported, J33059 or J33060 (REQ-1487, REQ-1488).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExtensionReport {
    /// The declaration it is reported at: a member's, or the class's.
    pub at: FileAstId,
    /// The index, among that declaration's annotations, of the one it is
    /// reported at, or `None` for the declaration itself (ADR-0688).
    pub annotation: Option<u32>,
    pub extension: SmolStr,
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
/// class takes them: a Java file's with its plugins' members appended, any
/// other file's own (ADR-0686).
pub fn source_declarations(db: &dyn Db, file: SourceFile) -> &Arc<ItemTree> {
    if file.language(db) == vlie_salsa::Language::Java {
        &java_declarations(db, file).tree
    } else {
        item_tree(db, file)
    }
}

/// Whether the Java class at `loc` of `file` has the default constructor
/// JLS 8.8.9 gives a class that declares none: a class, not an interface,
/// an enum, whose constructor javac makes in its own way, or a record, whose
/// canonical constructor is implicit. It reads the declarations every reader
/// takes, so a class whose only constructors a plugin adds has none
/// (REQ-1491).
pub fn has_default_constructor(db: &dyn Db, file: SourceFile, loc: &ItemLoc) -> bool {
    crate::navigate_class_item(source_declarations(db, file), loc).is_some_and(|class| {
        class.kind == ClassKind::Class
            && !class
                .members
                .iter()
                .any(|m| matches!(m, MemberItem::Constructor(_)))
    })
}

/// `file`'s declarations with each enabled plugin's members appended to
/// each class after its own (ADR-0686).
#[salsa::tracked(returns(ref))]
pub fn java_declarations(db: &dyn Db, file: SourceFile) -> JavaDeclarations {
    let base = item_tree(db, file);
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
    let loaded = loaded_extensions(db);
    let extensions: Vec<&Extension> = enabled
        .iter()
        .filter_map(|i| loaded.extensions.get(*i as usize))
        .map(|e| &**e)
        .collect();
    let file_context = FileContext::new(db, file, base);
    let mut tree = (**base).clone();
    let mut out = Extended::default();
    let mut items: Vec<Item> = tree.items.into_vec();
    for (index, item) in items.iter_mut().enumerate() {
        if let Item::Class(class) = item {
            extend_class(
                class,
                &ItemLoc::top_level(index as u32),
                &[],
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

#[derive(Default)]
struct Extended {
    synthetic: Vec<SyntheticMember>,
    failures: Vec<ExtensionFailure>,
    facts: Vec<ExtensionFact>,
    reports: Vec<ExtensionReport>,
}

/// The configuration files on `file`'s directory path up to the project
/// root, nearest first, with the name each has (ADR-0687, REQ-1484). The
/// value is compared, so an edit to one file reruns only the files whose
/// list it changes.
#[salsa::tracked(returns(ref))]
pub fn extension_config(db: &dyn Db, file: SourceFile) -> Box<[(SmolStr, api::ConfigFile)]> {
    let Some(input) = db.extension_config_files() else {
        return Box::default();
    };
    let root = input.root(db).as_str();
    let files = input.files(db);
    if files.is_empty() {
        return Box::default();
    }
    let imported = input.imported(db);
    let by_path = |path: &SmolStr| {
        files
            .iter()
            .chain(imported.iter())
            .find(|f| &f.path() == path)
    };
    let path = file.path(db).as_str();
    let mut found = Vec::new();
    let mut dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    loop {
        if !is_within(dir, root) {
            break;
        }
        for f in files.iter().filter(|f| f.dir == dir) {
            let relative = dir
                .strip_prefix(root)
                .unwrap_or(dir)
                .trim_start_matches('/');
            let mut imports = Vec::new();
            let mut visited = vec![f.path()];
            flatten_imports(&f.imports, &by_path, &mut visited, &mut imports);
            found.push((
                f.name.clone(),
                api::ConfigFile {
                    dir: relative.into(),
                    text: f.text.clone(),
                    imports,
                },
            ));
        }
        if dir == root || dir.is_empty() {
            break;
        }
        dir = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
    found.into_boxed_slice()
}

/// The files `paths` name, each one's own imports before it, depth first in
/// the order written, a file already in `visited` left out so a cycle ends
/// (ADR-0688, REQ-1498).
fn flatten_imports<'a>(
    paths: &[SmolStr],
    by_path: &impl Fn(&SmolStr) -> Option<&'a vlie_salsa::ExtensionConfigFile>,
    visited: &mut Vec<SmolStr>,
    out: &mut Vec<api::ImportedConfig>,
) {
    for path in paths {
        if visited.contains(path) {
            continue;
        }
        visited.push(path.clone());
        let Some(file) = by_path(path) else {
            continue;
        };
        flatten_imports(&file.imports, by_path, visited, out);
        out.push(api::ImportedConfig {
            path: path.clone(),
            text: file.text.clone(),
        });
    }
}

/// Whether the directory `dir` is `root` or lies under it.
fn is_within(dir: &str, root: &str) -> bool {
    root.is_empty()
        || dir == root
        || dir
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/') || root.ends_with('/'))
}

/// The types whose locals take their initializer's type in `file`, by
/// qualified name, from every extension that runs on it (ADR-0687,
/// REQ-1471).
#[salsa::tracked(returns(ref))]
pub fn extension_local_types(db: &dyn Db, file: SourceFile) -> Box<[(SmolStr, LocalKind)]> {
    let loaded = loaded_extensions(db);
    enabled_extensions(db, file)
        .iter()
        .filter_map(|i| loaded.extensions.get(*i as usize))
        .flat_map(|e| e.local_types().iter().cloned())
        .collect()
}

/// The annotations that make a local class of `file` a helper, by
/// qualified name, from every extension that runs on it (ADR-0688,
/// REQ-1494).
#[salsa::tracked(returns(ref))]
pub fn extension_helpers(db: &dyn Db, file: SourceFile) -> Box<[SmolStr]> {
    let loaded = loaded_extensions(db);
    enabled_extensions(db, file)
        .iter()
        .filter_map(|i| loaded.extensions.get(*i as usize))
        .flat_map(|e| e.helpers().iter().cloned())
        .collect()
}

/// The annotations that exempt the body of a method of an anonymous or
/// local class of `file` from reporting checked exceptions, by qualified
/// name, from every extension that runs on it: the methods no plugin reads,
/// whose exemption no `sneaky_throws` fact can state (ADR-0687, REQ-1472).
#[salsa::tracked(returns(ref))]
pub fn extension_sneaky_throws_annotations(db: &dyn Db, file: SourceFile) -> Box<[SmolStr]> {
    let loaded = loaded_extensions(db);
    enabled_extensions(db, file)
        .iter()
        .filter_map(|i| loaded.extensions.get(*i as usize))
        .flat_map(|e| e.sneaky_throws_annotations().iter().cloned())
        .collect()
}

/// The elements of a plugin's own annotations, by qualified annotation
/// name, that the processor takes out before javac reads the annotation, so
/// no element check reports them, from every extension that runs on `file`
/// (ADR-0688).
#[salsa::tracked(returns(ref))]
pub fn extension_stripped_elements(db: &dyn Db, file: SourceFile) -> Box<[(SmolStr, SmolStr)]> {
    let loaded = loaded_extensions(db);
    enabled_extensions(db, file)
        .iter()
        .filter_map(|i| loaded.extensions.get(*i as usize))
        .flat_map(|e| {
            e.annotations().iter().flat_map(move |a| {
                e.stripped_elements()
                    .iter()
                    .map(move |el| (a.clone(), el.clone()))
            })
        })
        .collect()
}

/// What a name written in one file, an annotation's or a local's type,
/// means by the file's declarations and imports: the rule a plugin's view
/// of an annotation follows, which the body facts read so they and the
/// plugin agree (ADR-0688).
pub struct WrittenNames<'a>(FileContext<'a>);

impl<'a> WrittenNames<'a> {
    /// The names of `file`.
    pub fn new(db: &'a dyn Db, file: SourceFile) -> Self {
        WrittenNames(FileContext::new(db, file, item_tree(db, file)))
    }

    /// The qualified name `written`, dot-separated segments, means, or
    /// `None` when nothing names it.
    pub fn meaning(&self, written: &[&str]) -> Option<SmolStr> {
        self.0.qualify(written)
    }
}

/// What a plugin's view of a class needs from its file: the package, the
/// imports, and a way to tell which class a written annotation name means.
struct FileContext<'a> {
    language: vlie_salsa::Language,
    db: &'a dyn Db,
    key: ClassViewKey<'a>,
    package: SmolStr,
    tree: &'a ItemTree,
    imports: Vec<api::ImportDecl>,
    config: &'a [(SmolStr, api::ConfigFile)],
}

fn joined(names: &[Name]) -> String {
    names.iter().map(Name::as_str).collect::<Vec<_>>().join(".")
}

impl<'a> FileContext<'a> {
    fn new(db: &'a dyn Db, file: SourceFile, tree: &'a ItemTree) -> Self {
        let package: SmolStr = tree
            .package
            .as_ref()
            .map(|p| joined(p.segments()).into())
            .unwrap_or_default();
        let imports = tree
            .imports
            .iter()
            .filter_map(|import| match import {
                ImportItem::Named { path, .. } => Some(api::ImportDecl {
                    path: joined(path).into(),
                    is_static: false,
                    star: false,
                }),
                ImportItem::Star { path, .. } => Some(api::ImportDecl {
                    path: joined(path).into(),
                    is_static: false,
                    star: true,
                }),
                ImportItem::StaticNamed { path, member, .. } => Some(api::ImportDecl {
                    path: format!("{}.{member}", joined(path)).into(),
                    is_static: true,
                    star: false,
                }),
                ImportItem::StaticStar { path, .. } => Some(api::ImportDecl {
                    path: joined(path).into(),
                    is_static: true,
                    star: true,
                }),
                ImportItem::Module { .. } => None,
            })
            .collect();
        FileContext {
            language: file.language(db),
            db,
            key: ClassViewKey::of_file(db, file.file_id(db)),
            package,
            tree,
            imports,
            config: extension_config(db, file),
        }
    }

    /// The configuration files `extension`'s manifest names, nearest first.
    fn config_for(&self, extension: &Extension) -> Vec<api::ConfigFile> {
        self.config
            .iter()
            .filter(|(name, _)| extension.config_files().contains(name))
            .map(|(_, file)| file.clone())
            .collect()
    }

    /// Whether a class `package.name` exists in the workspace or on the
    /// class path the file reads.
    fn class_exists(&self, package: &str, name: &str) -> bool {
        !workspace_type_index(self.db)
            .lookup(package, name)
            .is_empty()
            || class_copy_named(self.db, self.key, &format!("{package}.{name}")).is_some()
    }

    /// The qualified name a written annotation name means, as the file's
    /// declarations and imports give it, or `None` when none does.
    fn qualify(&self, written: &[&str]) -> Option<SmolStr> {
        let (first, rest) = written.split_first()?;
        let declared_here = self.tree.items.iter().any(
            |item| matches!(item, Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == *first)),
        );
        let single = self
            .imports
            .iter()
            .find(|i| !i.is_static && !i.star && i.path.rsplit('.').next() == Some(*first));
        let base: Option<String> = if let Some(import) = single {
            Some(import.path.to_string())
        } else if declared_here {
            Some(if self.package.is_empty() {
                (*first).to_string()
            } else {
                format!("{}.{first}", self.package)
            })
        } else {
            self.imports
                .iter()
                .filter(|i| i.star && !i.is_static)
                .find(|i| self.class_exists(&i.path, first))
                .map(|i| format!("{}.{first}", i.path))
        };
        match base {
            Some(base) if rest.is_empty() => Some(base.into()),
            Some(base) => Some(format!("{base}.{}", rest.join(".")).into()),
            None if !rest.is_empty() => Some(written.join(".").into()),
            None => None,
        }
    }
}

fn access(visibility: Visibility) -> api::Access {
    match visibility {
        Visibility::Public => api::Access::Public,
        Visibility::Protected => api::Access::Protected,
        Visibility::PackagePrivate => api::Access::Package,
        Visibility::Internal => api::Access::Internal,
        Visibility::Private => api::Access::Private,
    }
}

fn visibility(access: api::Access) -> Visibility {
    match access {
        api::Access::Public => Visibility::Public,
        api::Access::Protected => Visibility::Protected,
        api::Access::Package => Visibility::PackagePrivate,
        api::Access::Internal => Visibility::Internal,
        api::Access::Private => Visibility::Private,
    }
}

fn java_output_visibility(access: api::Access, output: &str) -> Result<Visibility, String> {
    if access == api::Access::Internal {
        return Err(format!(
            "{output} output with internal visibility is unsupported"
        ));
    }
    Ok(visibility(access))
}

fn modifier_names(modifiers: Modifiers) -> Vec<SmolStr> {
    [
        (Modifiers::STATIC, "static"),
        (Modifiers::OPEN, "open"),
        (Modifiers::DATA, "data"),
        (Modifiers::INLINE, "inline"),
        (Modifiers::VALUE, "value"),
        (Modifiers::INNER, "inner"),
        (Modifiers::LATEINIT, "lateinit"),
        (Modifiers::CONST, "const"),
        (Modifiers::OPERATOR, "operator"),
        (Modifiers::INFIX, "infix"),
        (Modifiers::SUSPEND, "suspend"),
        (Modifiers::EXPECT, "expect"),
        (Modifiers::ACTUAL, "actual"),
        (Modifiers::FINAL, "final"),
        (Modifiers::ABSTRACT, "abstract"),
        (Modifiers::DEFAULT, "default"),
        (Modifiers::SEALED, "sealed"),
        (Modifiers::NON_SEALED, "non-sealed"),
        (Modifiers::TRANSIENT, "transient"),
        (Modifiers::VOLATILE, "volatile"),
        (Modifiers::NATIVE, "native"),
        (Modifiers::SYNCHRONIZED, "synchronized"),
        (Modifiers::STRICTFP, "strictfp"),
    ]
    .into_iter()
    .filter(|(flag, _)| modifiers.contains(*flag))
    .map(|(_, name)| SmolStr::new(name))
    .collect()
}

fn nullness(n: Nullability) -> api::Nullness {
    match n {
        Nullability::NotNull => api::Nullness::NotNull,
        Nullability::Nullable => api::Nullness::Nullable,
        _ => api::Nullness::Unknown,
    }
}

fn nullability(n: api::Nullness) -> Nullability {
    match n {
        api::Nullness::NotNull => Nullability::NotNull,
        api::Nullness::Nullable => Nullability::Nullable,
        api::Nullness::Unknown => Nullability::Unknown,
    }
}

fn primitive_name(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::Boolean => "boolean",
        PrimitiveType::Byte => "byte",
        PrimitiveType::Short => "short",
        PrimitiveType::Int => "int",
        PrimitiveType::Long => "long",
        PrimitiveType::Float => "float",
        PrimitiveType::Double => "double",
        PrimitiveType::Char => "char",
        PrimitiveType::Void => "void",
    }
}

fn primitive_of(name: &str) -> Option<PrimitiveType> {
    Some(match name {
        "boolean" => PrimitiveType::Boolean,
        "byte" => PrimitiveType::Byte,
        "short" => PrimitiveType::Short,
        "int" => PrimitiveType::Int,
        "long" => PrimitiveType::Long,
        "float" => PrimitiveType::Float,
        "double" => PrimitiveType::Double,
        "char" => PrimitiveType::Char,
        "void" => PrimitiveType::Void,
        _ => return None,
    })
}

/// The API's form of a type the source writes.
fn api_type(ty: &TypeRef) -> api::Type {
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } => {
            let mut path = joined(qualifier);
            if !path.is_empty() {
                path.push('.');
            }
            path.push_str(name.as_str());
            api::Type::Class {
                name: path.into(),
                args: type_args.iter().map(api_type).collect(),
                nullable: nullness(*nullable),
            }
        }
        TypeRef::TypeVariable { name, nullable } => api::Type::Class {
            name: name.as_str().into(),
            args: Vec::new(),
            nullable: nullness(*nullable),
        },
        TypeRef::Array { element, nullable } => api::Type::Array {
            element: Box::new(api_type(element)),
            nullable: nullness(*nullable),
        },
        TypeRef::Primitive(p) => api::Type::Primitive(primitive_name(*p).into()),
        TypeRef::Wildcard { bound } => api::Type::Wildcard {
            bound: bound.as_ref().map(|(direction, t)| {
                let direction = match direction {
                    WildcardBound::Extends => api::WildcardBound::Extends,
                    WildcardBound::Super => api::WildcardBound::Super,
                };
                (direction, Box::new(api_type(t)))
            }),
        },
        TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => api_type(inner),
        TypeRef::Intersection(types) => {
            api::Type::Intersection(types.iter().map(api_type).collect())
        }
        TypeRef::Function {
            receiver,
            params,
            ret,
            suspend,
            nullable,
            context,
        } if context.is_empty() => api::Type::Function {
            receiver: receiver.as_ref().map(|t| Box::new(api_type(t))),
            params: params.iter().map(api_type).collect(),
            ret: Box::new(api_type(ret)),
            suspend: *suspend,
            kind: api::FunctionKind::Function,
            nullable: nullness(*nullable),
        },
        TypeRef::Function { .. } | TypeRef::Error => api::Type::Other,
    }
}

/// The item tree's form of a type a plugin returned.
fn type_ref(ty: &api::Type) -> Result<TypeRef, String> {
    Ok(match ty {
        api::Type::Class {
            name,
            args,
            nullable,
        } => {
            let mut segments: Vec<Name> = name.split('.').map(Name::new).collect();
            let last = segments.pop().unwrap_or_else(|| Name::new(""));
            TypeRef::Named {
                qualifier: segments.into_boxed_slice(),
                name: last,
                type_args: args.iter().map(type_ref).collect::<Result<_, _>>()?,
                qualifier_args: Box::default(),
                nullable: nullability(*nullable),
            }
        }
        api::Type::Primitive(name) => primitive_of(name).map_or(TypeRef::Error, TypeRef::Primitive),
        api::Type::Array { element, nullable } => TypeRef::Array {
            nullable: nullability(*nullable),
            element: Box::new(type_ref(element)?),
        },
        api::Type::Wildcard { bound } => TypeRef::Wildcard {
            bound: bound
                .as_ref()
                .map(|(direction, t)| {
                    let direction = match direction {
                        api::WildcardBound::Extends => WildcardBound::Extends,
                        api::WildcardBound::Super => WildcardBound::Super,
                    };
                    Ok::<_, String>((direction, Box::new(type_ref(t)?)))
                })
                .transpose()?,
        },
        api::Type::Intersection(types) => {
            TypeRef::Intersection(types.iter().map(type_ref).collect::<Result<_, _>>()?)
        }
        api::Type::Function { .. } => return Err("function_type output is unsupported".into()),
        api::Type::Other => TypeRef::Error,
    })
}

/// The value a plugin reads for one annotation argument.
fn annotation_value(arg: &AnnotationArgument, file: &FileContext<'_>) -> api::AnnotationValue {
    if let Some(elements) = &arg.elements {
        api::AnnotationValue::List(elements.iter().map(|e| annotation_value(e, file)).collect())
    } else if let Some(a) = &arg.annotation {
        api::AnnotationValue::Annotation(Box::new(annotation_decl(a, file)))
    } else if let Some(b) = arg.boolean {
        api::AnnotationValue::Bool(b)
    } else if let Some(s) = &arg.string_value {
        api::AnnotationValue::Str(s.clone())
    } else if let Some(segments) = &arg.class_literal {
        api::AnnotationValue::Class(api::Type::Class {
            name: joined(segments).into(),
            args: Vec::new(),
            nullable: api::Nullness::Unknown,
        })
    } else if let Some(c) = &arg.enum_constant {
        api::AnnotationValue::EnumConstant(c.as_str().into())
    } else {
        api::AnnotationValue::Other
    }
}

fn annotation_decl(a: &Annotation, file: &FileContext<'_>) -> api::AnnotationDecl {
    let mut written: Vec<&str> = a
        .qualifier
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(Name::as_str)
        .collect();
    written.push(a.name.as_str());
    let values = a
        .arguments
        .iter()
        .map(|arg| {
            let key: SmolStr = arg
                .name
                .as_ref()
                .map_or_else(|| SmolStr::new("value"), |n| n.as_str().into());
            (key, annotation_value(arg, file))
        })
        .collect();
    api::AnnotationDecl {
        name: written.join(".").into(),
        qualified_name: file.qualify(&written),
        values,
    }
}

fn annotations(list: &[Annotation], file: &FileContext<'_>) -> Vec<api::AnnotationDecl> {
    list.iter().map(|a| annotation_decl(a, file)).collect()
}

fn param_decl(p: &ParamItem, file: &FileContext<'_>) -> api::ParamDecl {
    api::ParamDecl {
        name: p.name.as_str().into(),
        ty: api_type(&p.type_ref),
        annotations: annotations(&p.annotations, file),
    }
}

fn type_param_decl(tp: &TypeParam) -> api::TypeParamDecl {
    api::TypeParamDecl {
        name: tp.name.as_str().into(),
        bounds: tp.bounds.iter().map(api_type).collect(),
    }
}

fn modality(modifiers: Modifiers, default: api::Modality) -> api::Modality {
    if modifiers.contains(Modifiers::SEALED) {
        api::Modality::Sealed
    } else if modifiers.contains(Modifiers::ABSTRACT) {
        api::Modality::Abstract
    } else if modifiers.contains(Modifiers::FINAL) {
        api::Modality::Final
    } else if modifiers.contains(Modifiers::OPEN) || modifiers.contains(Modifiers::OVERRIDE) {
        api::Modality::Open
    } else {
        default
    }
}

fn class_modality(class: &ClassItem, language: vlie_salsa::Language) -> api::Modality {
    let default = match class.kind {
        ClassKind::AnnotationDecl if language == vlie_salsa::Language::Kotlin => {
            api::Modality::Final
        }
        ClassKind::Interface | ClassKind::AnnotationDecl => api::Modality::Abstract,
        ClassKind::Record | ClassKind::Object | ClassKind::CompanionObject => api::Modality::Final,
        ClassKind::Enum
            if language == vlie_salsa::Language::Java && class.is_implicitly_sealed_enum() =>
        {
            api::Modality::Sealed
        }
        ClassKind::Enum => api::Modality::Final,
        _ if language == vlie_salsa::Language::Java => api::Modality::Open,
        _ => api::Modality::Final,
    };
    modality(class.modifiers, default)
}

fn method_modality(
    method: &FunctionItem,
    owner: ClassKind,
    language: vlie_salsa::Language,
) -> api::Modality {
    let default = if method.visibility == Visibility::Private {
        api::Modality::Final
    } else if matches!(owner, ClassKind::Interface | ClassKind::AnnotationDecl) {
        if method.has_body {
            api::Modality::Open
        } else {
            api::Modality::Abstract
        }
    } else if language == vlie_salsa::Language::Java {
        api::Modality::Open
    } else {
        api::Modality::Final
    };
    modality(method.modifiers, default)
}

fn property_modality(property: &crate::PropertyItem, owner: ClassKind) -> api::Modality {
    let default = if property.visibility == Visibility::Private {
        api::Modality::Final
    } else if owner == ClassKind::Interface {
        if property.accessors.iter().any(|a| a.has_body) {
            api::Modality::Open
        } else {
            api::Modality::Abstract
        }
    } else {
        api::Modality::Final
    };
    modality(property.modifiers, default)
}

fn class_kind(kind: ClassKind, modifiers: Modifiers) -> api::ClassKind {
    match kind {
        ClassKind::Interface if modifiers.contains(Modifiers::FUN) => api::ClassKind::FunInterface,
        ClassKind::Interface => api::ClassKind::Interface,
        ClassKind::Enum => api::ClassKind::Enum,
        ClassKind::Record => api::ClassKind::Record,
        ClassKind::AnnotationDecl => api::ClassKind::Annotation,
        ClassKind::Class if modifiers.contains(Modifiers::VALUE) => api::ClassKind::ValueClass,
        ClassKind::Class => api::ClassKind::Class,
        ClassKind::Object => api::ClassKind::Object,
        ClassKind::CompanionObject => api::ClassKind::CompanionObject,
    }
}

/// The plugin's view of `class`, nested in `enclosing`.
fn class_decl(
    class: &ClassItem,
    name: &str,
    enclosing: &[SmolStr],
    file: &FileContext<'_>,
) -> api::ClassDecl {
    let mut decl = api::ClassDecl {
        name: name.into(),
        kind: class_kind(class.kind, class.modifiers),
        modality: class_modality(class, file.language),
        properties: Vec::new(),
        access: access(class.visibility),
        modifiers: modifier_names(class.modifiers),
        annotations: annotations(&class.annotations, file),
        type_params: class.type_params.iter().map(type_param_decl).collect(),
        fields: Vec::new(),
        record_components: class
            .record_components
            .iter()
            .map(|c| param_decl(c, file))
            .collect(),
        constructors: Vec::new(),
        methods: Vec::new(),
        nested: Vec::new(),
        enclosing: enclosing.to_vec(),
        package: file.package.clone(),
        imports: file.imports.clone(),
        superclass: class.superclass.as_ref().map(api_type),
        interfaces: class.interfaces.iter().map(api_type).collect(),
        config: Vec::new(),
    };
    for (slot, member) in class.members.iter().enumerate() {
        let slot = slot as u32;
        match member {
            MemberItem::Field(f) => decl.fields.push(api::FieldDecl {
                slot,
                name: f.name.as_str().into(),
                ty: api_type(&f.type_ref),
                access: access(f.visibility),
                modifiers: modifier_names(f.modifiers),
                annotations: annotations(&f.annotations, file),
                has_initializer: f.has_initializer,
            }),
            MemberItem::Property(p) => decl.properties.push(api::PropertyDecl {
                slot,
                name: p.name.as_str().into(),
                ty: p.type_ref.as_ref().map(api_type),
                receiver: p.receiver_type.as_ref().map(api_type),
                access: access(p.visibility),
                modality: property_modality(p, class.kind),
                modifiers: modifier_names(p.modifiers),
                annotations: annotations(&p.annotations, file),
                is_var: p.is_var,
                has_initializer: p.has_initializer,
            }),
            MemberItem::Method(m) => decl.methods.push(api::MethodDecl {
                modality: method_modality(m, class.kind, file.language),
                receiver: m.receiver_type.as_ref().map(api_type),
                slot,
                name: m.name.as_str().into(),
                params: m.params.iter().map(|p| param_decl(p, file)).collect(),
                returns: m.return_type.as_ref().map(api_type).or_else(|| {
                    (file.language == vlie_salsa::Language::Java)
                        .then(|| api::Type::Primitive("void".into()))
                }),
                access: access(m.visibility),
                modifiers: modifier_names(m.modifiers),
                annotations: annotations(&m.annotations, file),
                type_params: m.type_params.iter().map(type_param_decl).collect(),
                throws: m.throws.iter().map(api_type).collect(),
            }),
            MemberItem::Constructor(c) => decl.constructors.push(api::ConstructorDecl {
                slot,
                params: c.params.iter().map(|p| param_decl(p, file)).collect(),
                access: access(c.visibility),
                annotations: annotations(&c.annotations, file),
                type_params: c.type_params.iter().map(type_param_decl).collect(),
                throws: c.throws.iter().map(api_type).collect(),
            }),
            MemberItem::TypeAlias(alias) => decl.nested.push(api::NestedDecl {
                slot,
                name: alias.name.as_str().into(),
                kind: api::ClassKind::TypeAlias,
            }),
            MemberItem::Nested(n) => {
                let name = n
                    .name
                    .as_ref()
                    .map(Name::as_str)
                    .or_else(|| (n.kind == ClassKind::CompanionObject).then_some("Companion"));
                if let Some(name) = name {
                    decl.nested.push(api::NestedDecl {
                        slot,
                        name: name.into(),
                        kind: class_kind(n.kind, n.modifiers),
                    });
                }
            }
            _ => {}
        }
    }
    decl
}

/// The declaration a plugin names as a member's cause: the field or record
/// component `cause` names, or the class.
fn cause_id(class: &ClassItem, cause: Option<&SmolStr>) -> Result<FileAstId, String> {
    let Some(cause) = cause else {
        return Ok(class.ast_id);
    };
    class
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Field(f) if f.name.as_str() == cause.as_str() => Some(f.ast_id),
            _ => None,
        })
        .ok_or_else(|| format!("cause `{cause}` names no field of the class"))
}

fn params(ps: &[api::ParamOut]) -> Result<Box<[ParamItem]>, String> {
    ps.iter()
        .map(|p| {
            Ok(ParamItem {
                name: Name::new(p.name.as_str()),
                type_ref: type_ref(&p.ty)?,
                has_default: false,
                annotations: item_annotations(&p.annotations),
                modifiers: Modifiers::EMPTY,
            })
        })
        .collect()
}

/// The item tree's form of an annotation a plugin hands back: its written
/// name, and its arguments with their captured values and an empty range,
/// because no source holds them (ADR-0688).
fn item_annotation(a: &api::AnnotationDecl) -> Annotation {
    let mut segments: Vec<Name> = a.name.split('.').map(Name::new).collect();
    let name = segments.pop().unwrap_or_else(|| Name::new(""));
    Annotation {
        name,
        qualifier: (!segments.is_empty()).then(|| segments.into_boxed_slice()),
        arguments: a
            .values
            .iter()
            .map(|(key, value)| {
                item_argument((key != "value").then(|| Name::new(key.as_str())), value)
            })
            .collect(),
        use_site: None,
    }
}

fn item_argument(name: Option<Name>, value: &api::AnnotationValue) -> AnnotationArgument {
    let mut arg = AnnotationArgument {
        name,
        class_literal: None,
        enum_constant: None,
        boolean: None,
        number: None,
        string_value: None,
        elements: None,
        annotation: None,
    };
    match value {
        api::AnnotationValue::Bool(b) => arg.boolean = Some(*b),
        api::AnnotationValue::Str(s) => arg.string_value = Some(s.clone()),
        api::AnnotationValue::EnumConstant(c) => arg.enum_constant = Some(Name::new(c.as_str())),
        api::AnnotationValue::Class(api::Type::Class { name, .. }) => {
            arg.class_literal = Some(name.split('.').map(Name::new).collect());
        }
        api::AnnotationValue::List(values) => {
            arg.elements = Some(values.iter().map(|v| item_argument(None, v)).collect());
        }
        api::AnnotationValue::Annotation(a) => arg.annotation = Some(Box::new(item_annotation(a))),
        api::AnnotationValue::Class(_) | api::AnnotationValue::Other => {}
    }
    arg
}

fn item_annotations(list: &[api::AnnotationDecl]) -> Box<[Annotation]> {
    list.iter().map(item_annotation).collect()
}

fn flag(set: bool, flag: Modifiers) -> Modifiers {
    if set { flag } else { Modifiers::EMPTY }
}

fn type_params(tps: &[api::TypeParamDecl]) -> Result<Box<[TypeParam]>, String> {
    tps.iter()
        .map(|tp| {
            Ok(TypeParam {
                name: Name::new(tp.name.as_str()),
                bounds: tp.bounds.iter().map(type_ref).collect::<Result<_, _>>()?,
                variance: Variance::Invariant,
                is_reified: false,
                annotations: Box::default(),
            })
        })
        .collect()
}

/// The item-tree member a plugin's `member` becomes, its cause's
/// declaration standing for its own, inside a class of kind `in_kind`, with
/// what it carries besides; a constructor's assignments are the caller's to
/// check.
fn member_item(
    owner: &ClassItem,
    member: &Member,
    in_kind: ClassKind,
) -> Result<(MemberItem, MemberExtras), String> {
    let item = match member {
        Member::Property(_) => return Err("property output is unsupported".into()),
        Member::Method(m) => {
            if m.is_abstract && (m.is_final || m.is_static) {
                return Err(format!(
                    "method `{}` is abstract and also final or static",
                    m.name
                ));
            }
            MemberItem::Method(FunctionItem {
                ast_id: cause_id(owner, m.cause.as_ref())?,
                name: Name::new(m.name.as_str()),
                visibility: java_output_visibility(m.access, "method")?,
                modifiers: flag(m.is_static, Modifiers::STATIC)
                    | flag(m.is_final, Modifiers::FINAL)
                    | flag(m.is_abstract, Modifiers::ABSTRACT),
                type_params: type_params(&m.type_params)?,
                params: params(&m.params)?,
                return_type: Some(type_ref(&m.returns)?),
                receiver_type: None,
                context_params: Box::default(),
                annotations: item_annotations(&m.annotations),
                has_body: false,
                has_expression_body: false,
                has_default_value: false,
                throws: Box::default(),
            })
        }
        Member::Constructor(c) => MemberItem::Constructor(ConstructorItem {
            ast_id: cause_id(owner, c.cause.as_ref())?,
            visibility: java_output_visibility(c.access, "constructor")?,
            modifiers: Modifiers::EMPTY,
            type_params: Box::default(),
            params: params(&c.params)?,
            annotations: item_annotations(&c.annotations),
            throws: Box::default(),
        }),
        Member::Field(f) => {
            let field = MemberItem::Field(FieldItem {
                ast_id: cause_id(owner, f.cause.as_ref())?,
                name: Name::new(f.name.as_str()),
                visibility: java_output_visibility(f.access, "field")?,
                modifiers: flag(f.is_static, Modifiers::STATIC)
                    | flag(f.is_final, Modifiers::FINAL),
                type_ref: type_ref(&f.ty)?,
                annotations: item_annotations(&f.annotations),
                // A constant is the field's initializer, as a later plugin
                // reads it.
                has_initializer: f.constant.is_some(),
            });
            let extras = MemberExtras {
                constant: f.constant.as_ref().map(constant),
                ..MemberExtras::default()
            };
            return Ok((field, extras));
        }
        Member::EnumConstant(e) => {
            if in_kind != ClassKind::Enum {
                return Err(format!(
                    "enum constant `{}` is added to a class that isn't an enum",
                    e.name
                ));
            }
            MemberItem::EnumConstant(EnumConstantItem {
                ast_id: cause_id(owner, e.cause.as_ref())?,
                name: Name::new(e.name.as_str()),
                annotations: Box::default(),
                body_members: Box::default(),
                has_body: false,
                deprecated_by_doc: false,
            })
        }
        Member::NestedClass(n) => {
            let kind = match n.kind {
                api::NestedKind::Class => ClassKind::Class,
                api::NestedKind::Interface => ClassKind::Interface,
                api::NestedKind::Enum => ClassKind::Enum,
            };
            if n.is_abstract && n.is_final {
                return Err(format!("nested class `{}` is abstract and final", n.name));
            }
            if kind != ClassKind::Class && (n.superclass.is_some() || n.is_abstract || n.is_final) {
                return Err(format!(
                    "nested {} `{}` can't have a superclass, `abstract` or `final`",
                    class_kind(kind, Modifiers::EMPTY).as_str(),
                    n.name
                ));
            }
            let shell = ClassItem {
                ast_id: cause_id(owner, n.cause.as_ref())?,
                name: Some(Name::new(n.name.as_str())),
                kind,
                visibility: java_output_visibility(n.access, "nested_class")?,
                modifiers: flag(n.is_static, Modifiers::STATIC)
                    | flag(n.is_final, Modifiers::FINAL)
                    | flag(n.is_abstract, Modifiers::ABSTRACT),
                type_params: type_params(&n.type_params)?,
                superclass: n.superclass.as_ref().map(type_ref).transpose()?,
                interfaces: n
                    .interfaces
                    .iter()
                    .map(type_ref)
                    .collect::<Result<_, _>>()?,
                delegates: Box::default(),
                permits: Box::default(),
                record_components: Box::default(),
                members: Box::default(),
                annotations: item_annotations(&n.annotations),
            };
            // A new nested class's members name causes in its owner.
            let (mut members, extras): (Vec<_>, Vec<_>) = n
                .members
                .iter()
                .map(|m| member_item(owner, m, kind))
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .unzip();
            // An enum has the `values()` and `valueOf(String)` every enum
            // has (JLS 8.9.3), as the collector gives a source one.
            if kind == ClassKind::Enum {
                crate::collector::java::class::synthesize_enum_members(
                    shell.ast_id,
                    shell.name.as_ref(),
                    &mut members,
                );
            }
            let nested = MemberItem::Nested(Arc::new(ClassItem {
                members: members.into_boxed_slice(),
                ..shell
            }));
            let extras = MemberExtras {
                members: extras,
                ..MemberExtras::default()
            };
            return Ok((nested, extras));
        }
    };
    Ok((item, MemberExtras::default()))
}

/// The value a plugin's field constant gives Java analysis.
fn constant(value: &api::FieldConstant) -> Constant {
    use api::FieldConstant as F;
    match value {
        F::Boolean(v) => Constant::Boolean(*v),
        F::Byte(v) => Constant::Byte(*v),
        F::Short(v) => Constant::Short(*v),
        F::Char(v) => Constant::Char(*v),
        F::Int(v) => Constant::Int(*v),
        F::Long(v) => Constant::Long(*v),
        F::Float(v) => Constant::Float(*v),
        F::Double(v) => Constant::Double(*v),
        F::String(v) => Constant::String(v.clone().into()),
    }
}

/// A member's name and parameter count, for telling a member a class
/// already has.
fn signature(member: &MemberItem) -> Option<(Option<&str>, usize)> {
    match member {
        MemberItem::Method(m) => Some((Some(m.name.as_str()), m.params.len())),
        MemberItem::Constructor(c) => Some((None, c.params.len())),
        MemberItem::Field(f) => Some((Some(f.name.as_str()), usize::MAX)),
        _ => None,
    }
}

/// `class`, at `loc` in `enclosing`, with each plugin's members appended,
/// its nested classes first. A class is copied only when a plugin changes
/// it, so a class no plugin touches stays shared with the item tree
/// (ADR-0862 step 4).
fn extend_class(
    class: &mut Arc<ClassItem>,
    loc: &ItemLoc,
    enclosing: &[SmolStr],
    extensions: &[&Extension],
    file: &FileContext<'_>,
    out: &mut Extended,
) {
    let Some(name) = class.name.clone() else {
        return;
    };
    let mut inner = enclosing.to_vec();
    inner.push(name.as_str().into());
    for index in 0..class.members.len() {
        let MemberItem::Nested(original) = &class.members[index] else {
            continue;
        };
        let mut nested = Arc::clone(original);
        extend_class(
            &mut nested,
            &loc.clone().nested(index as u32),
            &inner,
            extensions,
            file,
            out,
        );
        if !Arc::ptr_eq(&nested, original) {
            Arc::make_mut(class).members[index] = MemberItem::Nested(nested);
        }
    }

    let mut decl = class_decl(class, name.as_str(), enclosing, file);
    for extension in extensions {
        decl.config = file.config_for(extension);
        if !extension.applies_to(&decl) {
            continue;
        }
        let called =
            extension.members_within(&decl, Budget::default(), || revision_cancelled(file.db));
        let checked = match called {
            Ok(output) => Checked::of(class, output, file),
            Err(CallError::Failed(failure)) => Err(failure.to_string()),
            Err(CallError::Cancelled) => {
                // The evaluator is gone, so the query can unwind now, and
                // nothing of this run is memoized.
                file.db.unwind_if_revision_cancelled();
                return;
            }
        };
        match checked {
            Ok(checked) if checked.changes_class() => {
                checked.apply(Arc::make_mut(class), loc, extension.name(), out);
            }
            Ok(checked) => checked.record_only(class, loc, extension.name(), out),
            Err(message) => out.failures.push(ExtensionFailure {
                class: class.ast_id,
                class_name: name.as_str().into(),
                extension: extension.name().into(),
                message,
            }),
        }
    }
}

/// Whether Salsa has cancelled `db`'s revision. It catches the unwind that
/// says so, so none crosses a plugin's frames. A cancellation stays set while
/// `db` is in the query, so a later `unwind_if_revision_cancelled` unwinds.
fn revision_cancelled(db: &dyn Db) -> bool {
    salsa::Cancelled::catch(AssertUnwindSafe(|| db.unwind_if_revision_cancelled())).is_err()
}

/// A change a plugin asked for to a source declaration, checked against the
/// class.
struct Modification {
    /// The member's slot, `None` for the class.
    slot: Option<usize>,
    visibility: Option<Visibility>,
    is_static: Option<bool>,
    is_final: Option<bool>,
    /// A field's new type (ADR-0688).
    ty: Option<TypeRef>,
    /// Annotations appended to the declaration (ADR-0688).
    annotations: Vec<Annotation>,
}

/// The annotations of the declaration `at` of `class` names as a cause: a
/// field's, or the class's own.
fn cause_annotations(class: &ClassItem, at: FileAstId) -> &[Annotation] {
    class
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Field(f) if f.ast_id == at => Some(&f.annotations[..]),
            _ => None,
        })
        .unwrap_or(&class.annotations[..])
}

/// The index among `annotations` of the one whose qualified name is `name`,
/// which the plugin's `what` names.
fn annotation_index(
    annotations: &[Annotation],
    name: &str,
    file: &FileContext<'_>,
    what: &str,
) -> Result<u32, String> {
    annotations
        .iter()
        .position(|a| annotation_decl(a, file).qualified_name.as_deref() == Some(name))
        .map(|i| i as u32)
        .ok_or_else(|| {
            format!("{what} names annotation `{name}`, which the declaration doesn't carry")
        })
}

/// The checked field assignments of a plugin constructor `c` of `class`,
/// or `None` when the plugin names none (ADR-0694).
fn constructor_init(
    class: &ClassItem,
    c: &api::ConstructorOut,
    file: &FileContext<'_>,
) -> Result<Option<PluginConstructorInit>, String> {
    let Some(assigns) = &c.assigns else {
        if c.origin.is_some() {
            return Err("a constructor names an origin but no assigned fields".into());
        }
        return Ok(None);
    };
    for name in assigns {
        let declared = class
            .members
            .iter()
            .any(|m| matches!(m, MemberItem::Field(f) if f.name.as_str() == name.as_str()));
        if !declared {
            return Err(format!(
                "a constructor assigns `{name}`, which is no field of the class"
            ));
        }
    }
    let at = cause_id(class, c.cause.as_ref())?;
    let origin = c
        .origin
        .as_deref()
        .map(|name| annotation_index(cause_annotations(class, at), name, file, "a constructor"))
        .transpose()?;
    Ok(Some(PluginConstructorInit {
        assigns: assigns.iter().cloned().collect(),
        origin,
    }))
}

/// A report checked against the class: the declaration it names and the
/// index of its annotation the report is at, if one.
struct CheckedReport {
    at: FileAstId,
    annotation: Option<u32>,
    message: String,
    error: bool,
}

/// One call's output, every value checked, so it applies whole or not at
/// all (REQ-1448).
struct Checked {
    /// Each member with what it carries besides its declaration.
    members: Vec<(MemberItem, MemberExtras)>,
    modifications: Vec<Modification>,
    facts: Vec<ClassFact>,
    reports: Vec<CheckedReport>,
}

impl Checked {
    fn of(
        class: &ClassItem,
        output: api::PluginOutput,
        file: &FileContext<'_>,
    ) -> Result<Checked, String> {
        let members = output
            .members
            .iter()
            .map(|m| {
                let (item, mut extras) = member_item(class, m, class.kind)?;
                if let Member::Constructor(c) = m {
                    extras.constructor_init = constructor_init(class, c, file)?;
                }
                Ok((item, extras))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut checked = Checked {
            members,
            modifications: Vec::new(),
            facts: Vec::new(),
            reports: Vec::new(),
        };
        for fact in output.facts {
            match fact {
                api::Fact::AddSupertype(_) => {
                    return Err("add_supertype output is unsupported".into());
                }
                api::Fact::SynthesizeCompanion(_) => {
                    return Err("synthesize_companion output is unsupported".into());
                }
                api::Fact::SynthesizeObject { .. } => {
                    return Err("synthesize_object output is unsupported".into());
                }
                api::Fact::SynthesizeTopLevel(_) => {
                    return Err("synthesize_top_level output is unsupported".into());
                }
                api::Fact::Modify {
                    modality,
                    slot,
                    access,
                    is_static,
                    is_final,
                    ty,
                    annotations,
                } => {
                    if modality.is_some() || access == Some(api::Access::Internal) {
                        return Err(
                            "modify output with Kotlin modality or access is unsupported".into(),
                        );
                    }
                    let slot = slot.map(|s| s as usize);
                    let target = slot.map(|at| (at, class.members.get(at)));
                    match target {
                        None
                        | Some((
                            _,
                            Some(
                                MemberItem::Field(_)
                                | MemberItem::Method(_)
                                | MemberItem::Nested(_),
                            ),
                        )) => {}
                        Some((_, Some(MemberItem::Constructor(_))))
                            if is_static.is_none() && is_final.is_none() => {}
                        Some((at, _)) => {
                            return Err(format!(
                                "modify names slot {at}, which no field, method or nested type of the class holds"
                            ));
                        }
                    }
                    match (&ty, target) {
                        (Some(ty), Some((at, Some(MemberItem::Field(field))))) => {
                            // A `modify` restating the field's own type
                            // leaves its initializer where it is.
                            if type_ref(ty)? != field.type_ref {
                                checked.facts.push(ClassFact::RetypedField {
                                    field_slot: at as u32,
                                });
                            }
                        }
                        (Some(_), _) => {
                            return Err(
                                "modify changes a type, which only a field's slot may".into()
                            );
                        }
                        (None, _) => {}
                    }
                    checked.modifications.push(Modification {
                        slot,
                        visibility: access.map(visibility),
                        is_static,
                        is_final,
                        ty: ty.as_ref().map(type_ref).transpose()?,
                        annotations: item_annotations(&annotations).into_vec(),
                    });
                }
                api::Fact::SneakyThrows { slot, types } => {
                    match class.members.get(slot as usize) {
                        Some(MemberItem::Method(_) | MemberItem::Constructor(_)) => {}
                        _ => {
                            return Err(format!(
                                "sneaky_throws names slot {slot}, which no method or constructor of the class holds"
                            ));
                        }
                    }
                    checked.facts.push(ClassFact::SneakyThrows {
                        slot,
                        types: types.iter().map(type_ref).collect::<Result<_, _>>()?,
                    });
                }
                api::Fact::ExtensionMethods {
                    types,
                    suppress_base_methods,
                } => {
                    checked.facts.push(ClassFact::ExtensionMethods {
                        types: types.iter().map(type_ref).collect::<Result<_, _>>()?,
                        suppress_base_methods,
                    });
                }
                api::Fact::ReportUses {
                    name,
                    message,
                    error,
                } => {
                    checked.facts.push(ClassFact::ReportUses {
                        name,
                        message,
                        error,
                    });
                }
                api::Fact::Delegate {
                    field,
                    types,
                    excludes,
                } => {
                    let Some(slot) = class.members.iter().position(
                        |m| matches!(m, MemberItem::Field(f) if f.name.as_str() == field.as_str()),
                    ) else {
                        return Err(format!(
                            "delegate names `{field}`, which is no field of the class"
                        ));
                    };
                    checked.facts.push(ClassFact::Delegate {
                        field_slot: slot as u32,
                        types: types.iter().map(type_ref).collect::<Result<_, _>>()?,
                        excludes: excludes.iter().map(type_ref).collect::<Result<_, _>>()?,
                    });
                }
                api::Fact::Report {
                    message,
                    cause,
                    error,
                    slot,
                    annotation,
                } => {
                    let (at, annotations) = match (slot, &cause) {
                        (Some(_), Some(_)) => {
                            return Err("a report names both a cause and a slot".into());
                        }
                        (Some(slot), None) => match class.members.get(slot as usize) {
                            Some(MemberItem::Field(f)) => (f.ast_id, &f.annotations[..]),
                            Some(MemberItem::Method(m)) => (m.ast_id, &m.annotations[..]),
                            Some(MemberItem::Constructor(c)) => (c.ast_id, &c.annotations[..]),
                            Some(MemberItem::Nested(n)) => (n.ast_id, &n.annotations[..]),
                            _ => {
                                return Err(format!(
                                    "report names slot {slot}, which no member of the class holds"
                                ));
                            }
                        },
                        (None, cause) => {
                            let at = cause_id(class, cause.as_ref())?;
                            (at, cause_annotations(class, at))
                        }
                    };
                    let annotation = annotation
                        .map(|name| annotation_index(annotations, &name, file, "report"))
                        .transpose()?;
                    checked.reports.push(CheckedReport {
                        at,
                        annotation,
                        message,
                        error,
                    });
                }
            }
        }
        Ok(checked)
    }

    fn apply(self, class: &mut ClassItem, loc: &ItemLoc, extension: &str, out: &mut Extended) {
        for m in self.modifications {
            let (vis, mods, annotations) = match m.slot {
                None => (
                    &mut class.visibility,
                    &mut class.modifiers,
                    &mut class.annotations,
                ),
                Some(at) => match &mut class.members[at] {
                    MemberItem::Field(f) => {
                        if let Some(ty) = m.ty.clone() {
                            f.type_ref = ty;
                        }
                        (&mut f.visibility, &mut f.modifiers, &mut f.annotations)
                    }
                    MemberItem::Method(f) => {
                        (&mut f.visibility, &mut f.modifiers, &mut f.annotations)
                    }
                    MemberItem::Constructor(c) => {
                        (&mut c.visibility, &mut c.modifiers, &mut c.annotations)
                    }
                    MemberItem::Nested(n) => {
                        let n = Arc::make_mut(n);
                        (&mut n.visibility, &mut n.modifiers, &mut n.annotations)
                    }
                    _ => continue,
                },
            };
            if !m.annotations.is_empty() {
                let mut all = std::mem::take(annotations).into_vec();
                all.extend(m.annotations);
                *annotations = all.into_boxed_slice();
            }
            if let Some(v) = m.visibility {
                *vis = v;
            }
            for (flag, set) in [
                (Modifiers::STATIC, m.is_static),
                (Modifiers::FINAL, m.is_final),
            ] {
                match set {
                    Some(true) => *mods |= flag,
                    Some(false) => *mods = Modifiers(mods.0 & !flag.0),
                    None => {}
                }
            }
        }
        record_facts_and_reports(self.facts, self.reports, class.ast_id, loc, extension, out);
        append(class, loc, extension, self.members, out);
    }

    /// Whether applying this output changes the class itself, and not only
    /// the facts and reports recorded beside it.
    fn changes_class(&self) -> bool {
        !self.members.is_empty() || !self.modifications.is_empty()
    }

    /// Records the facts and reports of an output that changes nothing in
    /// the class, so the class stays shared with the item tree.
    fn record_only(self, class: &ClassItem, loc: &ItemLoc, extension: &str, out: &mut Extended) {
        debug_assert!(!self.changes_class());
        record_facts_and_reports(self.facts, self.reports, class.ast_id, loc, extension, out);
    }
}

/// Records a plugin's facts about the class `class_id` at `loc` and the
/// reports it made.
fn record_facts_and_reports(
    facts: Vec<ClassFact>,
    reports: Vec<CheckedReport>,
    class_id: FileAstId,
    loc: &ItemLoc,
    extension: &str,
    out: &mut Extended,
) {
    for fact in facts {
        out.facts.push(ExtensionFact {
            class: loc.clone(),
            class_id,
            extension: extension.into(),
            fact,
        });
    }
    for r in reports {
        out.reports.push(ExtensionReport {
            at: r.at,
            annotation: r.annotation,
            extension: extension.into(),
            message: r.message,
            error: r.error,
        });
    }
}

/// Appends `items` to `class`, a nested class whose name the class already
/// declares adding its members to that class, and records each one.
fn append(
    class: &mut ClassItem,
    loc: &ItemLoc,
    extension: &str,
    items: Vec<(MemberItem, MemberExtras)>,
    out: &mut Extended,
) {
    let mut members = std::mem::take(&mut class.members).into_vec();
    for (item, extras) in items {
        let existing = match &item {
            MemberItem::Nested(new) => members.iter().position(|m| {
                matches!(m, MemberItem::Nested(old) if old.name.is_some() && old.name == new.name)
            }),
            _ => None,
        };
        match (existing, item) {
            (Some(at), MemberItem::Nested(new)) => {
                let MemberItem::Nested(old) = &mut members[at] else {
                    continue;
                };
                let old = Arc::make_mut(old);
                let new = Arc::unwrap_or_clone(new);
                let nested_loc = loc.clone().nested(at as u32);
                let mut old_members = std::mem::take(&mut old.members).into_vec();
                for (member, extras) in new
                    .members
                    .into_vec()
                    .into_iter()
                    .zip(nested_extras(extras.members))
                {
                    let clash = signature(&member)
                        .is_some_and(|sig| old_members.iter().any(|m| signature(m) == Some(sig)));
                    if clash {
                        continue;
                    }
                    let index = old_members.len() as u32;
                    record(&nested_loc, index, extension, &member, extras, out);
                    old_members.push(member);
                }
                old.members = old_members.into_boxed_slice();
            }
            (_, item) => {
                record(loc, members.len() as u32, extension, &item, extras, out);
                members.push(item);
            }
        }
    }
    class.members = members.into_boxed_slice();
}

/// Records `item`, a plugin member appended at `member_index` of the class
/// at `class`, with `extras`, and, when it is a nested class, each of its
/// members at every depth, so a constant of a field in a nested class of a
/// nested class reaches Java analysis as one in the class itself does.
fn record(
    class: &ItemLoc,
    member_index: u32,
    extension: &str,
    item: &MemberItem,
    extras: MemberExtras,
    out: &mut Extended,
) {
    let MemberExtras {
        constructor_init,
        constant,
        members,
    } = extras;
    if let MemberItem::Nested(nested) = item {
        let loc = class.clone().nested(member_index);
        for ((index, member), extras) in nested
            .members
            .iter()
            .enumerate()
            .zip(nested_extras(members))
        {
            record(&loc, index as u32, extension, member, extras, out);
        }
    }
    out.synthetic.push(SyntheticMember {
        class: class.clone(),
        member_index,
        extension: extension.into(),
        cause: member_ast_id(item),
        constructor_init,
        constant,
    });
}

/// `members`, the extras of each plugin member of a nested class, then empty
/// ones for the enum methods the nested class gains, which have none.
fn nested_extras(members: Vec<MemberExtras>) -> impl Iterator<Item = MemberExtras> {
    members
        .into_iter()
        .chain(std::iter::repeat_with(MemberExtras::default))
}

fn member_ast_id(member: &MemberItem) -> FileAstId {
    match member {
        MemberItem::Method(m) => m.ast_id,
        MemberItem::Field(f) => f.ast_id,
        MemberItem::Property(p) => p.ast_id,
        MemberItem::Constructor(c) => c.ast_id,
        MemberItem::EnumConstant(e) => e.ast_id,
        MemberItem::Initializer(i) => i.ast_id,
        MemberItem::Nested(n) => n.ast_id,
        MemberItem::TypeAlias(t) => t.ast_id,
    }
}

#[cfg(test)]
mod tests;

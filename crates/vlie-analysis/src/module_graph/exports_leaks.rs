// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `J25020`–`J25023`, javac's `exports` lint: a declaration in a package
//! its module exports to every module names a type in its signature that
//! the module's clients can't use (ADR-0394).
//!
//! The checked declarations are each type a client can see and the
//! `public` or `protected` members it declares itself; the checked names are
//! the types in their signatures and their `@Documented` annotations. A name
//! qualified by a type is checked at its qualifier, because the qualifier is
//! the type a client must reach first.

use std::sync::Arc;

use rowan::{NodeOrToken, TextRange};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{DeclKind, Name, TypeRef, Visibility};
use vlie_parser::{AstNode, SyntaxNode, SyntaxToken};
use vlie_resolve::import_map::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId, WellKnownAnnotation};

use super::module_path::{ModulePath, path_modules};
use super::{
    Descriptor, ModuleGraph, file_package, placement, visible_outside_package, warning_runs,
};
use crate::semantic::{SemanticContext, enclosing_class_path};

/// The four warnings, one per javac key.
const LEAK_CODES: [DiagnosticKind; 4] = [
    DiagnosticKind::ExportedApiTypeNotAccessible,
    DiagnosticKind::ExportedApiTypeNotExported,
    DiagnosticKind::ExportedApiTypeQualifiedExport,
    DiagnosticKind::ExportedApiTypeNotRequiredTransitive,
];

/// Whether a classpath entry is a JAR, the one kind of entry that is a
/// module on the module path; the JDK's image and `ct.sym` are not.
fn is_jar(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e == "jar")
}

/// Reports `J25020`–`J25023` over source file `file`, whose CST is `root`.
pub(super) fn emit_exports_leaks(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    graph: &ModuleGraph,
    out: &mut Vec<Diagnostic>,
) {
    let enabled: Vec<DiagnosticKind> = LEAK_CODES
        .into_iter()
        .filter(|&kind| warning_runs(db, file, kind))
        .collect();
    if enabled.is_empty() {
        return;
    }
    // The file's own descriptor decides what its module exports and
    // requires (REQ-2856).
    let Some((module, descriptor)) = graph.owner(db, file) else {
        return;
    };
    let Some(package) = file_package(root) else {
        return;
    };
    let descriptor = &graph.modules[module].descriptors[descriptor];
    if !descriptor
        .exports
        .iter()
        .any(|e| e.package == package && e.targets.is_empty())
    {
        return;
    }
    let options = vlie_salsa::javac_options_of(db, file.file_id(db));
    let on_source_path = matches!(
        placement(db, file),
        Some(vlie_salsa::ModulePlacement::SourcePath { .. })
    );
    let mut check = LeakCheck {
        db,
        semantic: SemanticContext::new(db, file),
        graph,
        module,
        descriptor,
        import_map: vlie_resolve::import_map::file_import_map(db, file),
        path_modules: path_modules(db, &options.module_path),
        class_path_is_unnamed: on_source_path || !options.module_path.is_empty(),
        client_reads: None,
        enabled,
        out,
    };
    for decl in root.descendants().filter(|n| is_type_decl(n.kind())) {
        if visible_outside_package(&decl) {
            check.type_decl(&decl);
        }
    }
}

fn is_type_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
    )
}

fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_TYPE
            | SyntaxKind::ARRAY_TYPE
            | SyntaxKind::WILDCARD_TYPE
            | SyntaxKind::PRIMITIVE_TYPE
    )
}

/// How a module exports a package.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Export {
    /// To every module.
    All,
    /// Only to the modules a `to` clause names.
    Qualified,
    /// Not at all.
    None,
}

/// How `exports`, as `(package, has a to clause)`, export `package`.
fn export_of<'a>(exports: impl Iterator<Item = (&'a str, bool)>, package: &str) -> Export {
    let mut state = Export::None;
    for (exported, qualified) in exports {
        if exported == package {
            if !qualified {
                return Export::All;
            }
            state = Export::Qualified;
        }
    }
    state
}

/// The modules a client of the declaring module reads through it: those
/// its `requires transitive` edges reach, followed through every module's
/// own `requires transitive` (JLS 7.7.1). `complete` is false when the walk
/// met a module with no descriptor, which may require more transitively, so
/// nothing can be said to be unread (REQ-9784).
struct ClientReads {
    modules: FxHashSet<SmolStr>,
    complete: bool,
}

struct LeakCheck<'a, 'db> {
    db: &'db dyn Db,
    semantic: SemanticContext<'db>,
    graph: &'a ModuleGraph,
    /// The declaring module's index in the graph.
    module: usize,
    /// The descriptor the file is compiled against.
    descriptor: &'a Descriptor,
    import_map: Arc<FileImportMap<'db>>,
    /// The module-path modules the file's javac options name, by classpath
    /// index (ADR-0535).
    path_modules: Arc<ModulePath>,
    /// Whether the compilation makes the class path the unnamed module: it
    /// names a module path or places the file on a module source path.
    class_path_is_unnamed: bool,
    client_reads: Option<ClientReads>,
    enabled: Vec<DiagnosticKind>,
    out: &'a mut Vec<Diagnostic>,
}

impl<'db> LeakCheck<'_, 'db> {
    /// A type a client can see: its annotations, type-parameter bounds,
    /// supertypes, record components and the members it declares.
    fn type_decl(&mut self, decl: &SyntaxNode) {
        self.annotations(decl);
        self.type_params(decl);
        for clause in decl.children().filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::SUPER_CLASS | SyntaxKind::IMPLEMENTS_LIST | SyntaxKind::EXTENDS_LIST
            )
        }) {
            // javac exempts a supertype named directly from the access
            // check alone; its type arguments are ordinary positions.
            self.types_in(&clause, true);
        }
        // javac checks a record's header only through the canonical
        // constructor it generates, implicit or compact, whose parameters
        // are copies of the components with the annotations that apply to
        // a parameter (`TypeEnter`'s record constructor); the accessors and
        // fields it generates are no trees it scans. An explicit canonical
        // constructor's parameters are checked as its own.
        if decl.kind() == SyntaxKind::RECORD_DECL {
            let components = record_components(decl);
            if !self.declares_explicit_canonical(decl, &components) {
                for component in &components {
                    self.component_annotations(component);
                    self.types_in(component, false);
                }
            }
        }
        let interface = matches!(
            decl.kind(),
            SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL
        );
        let members: Vec<SyntaxNode> = decl
            .children()
            .filter(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
            .flat_map(|body| body.children())
            .collect();
        for member in &members {
            match member.kind() {
                SyntaxKind::FIELD_DECL if exposed(member, interface) => {
                    self.annotations(member);
                    self.types_in(member, false);
                }
                SyntaxKind::METHOD_DECL if exposed(member, interface) => {
                    self.annotations(member);
                    self.type_params(member);
                    self.types_in(member, false);
                    self.params(member);
                    self.throws(member);
                    self.default_value(member);
                }
                // An enum's constructor is private, and a compact canonical
                // constructor declares no parameters of its own.
                SyntaxKind::CONSTRUCTOR_DECL
                    if decl.kind() != SyntaxKind::ENUM_DECL
                        && exposed(member, interface)
                        && member
                            .children()
                            .any(|c| c.kind() == SyntaxKind::PARAM_LIST) =>
                {
                    self.annotations(member);
                    self.type_params(member);
                    self.params(member);
                    self.throws(member);
                }
                _ => {}
            }
        }
    }

    /// The annotations on `node`, in its modifier list or as its children.
    fn annotations(&mut self, node: &SyntaxNode) {
        let annotations: Vec<SyntaxNode> = node
            .children()
            .flat_map(|c| {
                if c.kind() == SyntaxKind::MODIFIER_LIST {
                    c.children().collect::<Vec<_>>()
                } else {
                    vec![c]
                }
            })
            .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
            .collect();
        for annotation in &annotations {
            self.annotation(annotation);
        }
    }

    /// The annotations of a record component that the generated canonical
    /// constructor's parameter keeps: those whose `@Target` admits a
    /// parameter, or a type use, where it annotates the parameter's type.
    /// One whose declaration can't be read is left alone.
    fn component_annotations(&mut self, component: &SyntaxNode) {
        let annotations: Vec<SyntaxNode> = component
            .children()
            .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
            .collect();
        for annotation in &annotations {
            let segments = name_segments_of_annotation(annotation);
            let Some(type_id) = self.resolve(&segments, annotation) else {
                continue;
            };
            let applies = |element| {
                crate::semantic::java::annotations::annotation_applies_to(self.db, type_id, element)
            };
            if applies("PARAMETER") == Some(true) || applies("TYPE_USE") == Some(true) {
                self.annotation(annotation);
            }
        }
    }

    /// Whether the record `decl` declares its canonical constructor in the
    /// non-compact form, so javac generates none from its header: a
    /// constructor whose parameters' erased types are the `components`'.
    /// A constructor of the components' arity counts unless a parameter
    /// type is known to differ, so an unresolved name never puts the header
    /// back in the API.
    fn declares_explicit_canonical(&self, decl: &SyntaxNode, components: &[SyntaxNode]) -> bool {
        let wanted: Vec<Option<String>> = components.iter().map(|c| self.shape_of(c)).collect();
        decl.children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|m| m.kind() == SyntaxKind::CONSTRUCTOR_DECL)
            .filter_map(|ctor| ctor.children().find(|c| c.kind() == SyntaxKind::PARAM_LIST))
            .any(|list| {
                let params: Vec<SyntaxNode> = list
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::PARAM)
                    .collect();
                params.len() == wanted.len()
                    && params.iter().zip(&wanted).all(|(param, want)| {
                        match (self.shape_of(param), want) {
                            (Some(own), Some(want)) => own == *want,
                            _ => true,
                        }
                    })
            })
    }

    /// The erased type a parameter or record component declares
    /// (`declared_erasure`).
    fn shape_of(&self, declaration: &SyntaxNode) -> Option<String> {
        crate::semantic::declared_erasure(&self.semantic, declaration)
    }

    /// The bounds of the type parameters `node` declares.
    fn type_params(&mut self, node: &SyntaxNode) {
        let bounds: Vec<SyntaxNode> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
            .flat_map(|param| param.children())
            .filter(|c| c.kind() == SyntaxKind::TYPE_BOUND)
            .collect();
        for bound in &bounds {
            self.types_in(bound, false);
        }
    }

    /// A method's or constructor's parameters, its receiver parameter left
    /// out.
    fn params(&mut self, member: &SyntaxNode) {
        let params: Vec<SyntaxNode> = member
            .children()
            .filter(|c| c.kind() == SyntaxKind::PARAM_LIST)
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::PARAM)
            .filter(|p| {
                !p.children_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::THIS_KW)
            })
            .collect();
        for param in &params {
            self.annotations(param);
            self.types_in(param, false);
        }
    }

    fn throws(&mut self, member: &SyntaxNode) {
        let lists: Vec<SyntaxNode> = member
            .children()
            .filter(|c| c.kind() == SyntaxKind::THROWS_LIST)
            .collect();
        for list in &lists {
            self.types_in(list, false);
        }
    }

    /// The class literals of an annotation element's `default` value.
    fn default_value(&mut self, member: &SyntaxNode) {
        let after_default = member
            .children_with_tokens()
            .skip_while(|c| c.kind() != SyntaxKind::DEFAULT_KW)
            .filter_map(|c| c.into_node());
        let literals: Vec<SyntaxNode> = after_default
            .flat_map(|value| value.descendants())
            .filter(|n| n.kind() == SyntaxKind::CLASS_LITERAL_EXPR)
            .collect();
        for literal in &literals {
            let Some(named) = literal.first_child() else {
                continue;
            };
            let segments = name_segments(&named);
            self.named(&segments, literal, false);
        }
    }

    /// Each type node that is a direct child of `node`.
    fn types_in(&mut self, node: &SyntaxNode, direct: bool) {
        let types: Vec<SyntaxNode> = node.children().filter(|c| is_type_node(c.kind())).collect();
        for ty in &types {
            self.ty(ty, direct);
        }
    }

    /// Walks nested type arguments, array and wildcard bounds using a
    /// worklist. A class name is checked after its annotations and arguments,
    /// preserving the lint's emission order.
    fn ty(&mut self, node: &SyntaxNode, direct: bool) {
        enum Step {
            Type(SyntaxNode, bool),
            Name(SyntaxNode, Vec<Segment>, bool),
        }

        let mut steps = vec![Step::Type(node.clone(), direct)];
        while let Some(step) = steps.pop() {
            let (node, direct) = match step {
                Step::Type(node, direct) => (node, direct),
                Step::Name(node, segments, direct) => {
                    self.named(&segments, &node, direct);
                    continue;
                }
            };
            match node.kind() {
                SyntaxKind::CLASS_TYPE => {
                    let mut segments = Vec::new();
                    let mut args = Vec::new();
                    let mut annotations = Vec::new();
                    flatten_class_type(&node, &mut segments, &mut args, &mut annotations);
                    for annotation in &annotations {
                        self.annotation(annotation);
                    }
                    steps.push(Step::Name(node, segments, direct));
                    for list in args.into_iter().rev() {
                        let types: Vec<SyntaxNode> = list
                            .children()
                            .filter(|c| c.kind() == SyntaxKind::TYPE_ARG)
                            .flat_map(|arg| arg.children())
                            .filter(|c| is_type_node(c.kind()))
                            .collect();
                        steps.extend(types.into_iter().rev().map(|ty| Step::Type(ty, false)));
                    }
                }
                SyntaxKind::ARRAY_TYPE | SyntaxKind::WILDCARD_TYPE => {
                    self.annotations(&node);
                    let types: Vec<SyntaxNode> =
                        node.children().filter(|c| is_type_node(c.kind())).collect();
                    steps.extend(types.into_iter().rev().map(|ty| Step::Type(ty, false)));
                }
                _ => {}
            }
        }
    }

    /// An annotation, checked when its type is `@Documented`.
    fn annotation(&mut self, node: &SyntaxNode) {
        let segments = name_segments_of_annotation(node);
        let Some(full) = self.resolve(&segments, node) else {
            return;
        };
        if self.documented(full) {
            self.named(&segments, node, false);
        }
    }

    /// The type a name written at `at` names first: the segment after its
    /// package, which is the qualifier of a nested type written through
    /// its enclosing type.
    fn named(&mut self, segments: &[Segment], at: &SyntaxNode, direct: bool) {
        let Some((_, first)) = segments.first() else {
            return;
        };
        if is_type_variable(at, first.text()) {
            return;
        }
        let path = enclosing_class_path(self.db, self.import_map.file, at);
        for end in 1..=segments.len() {
            let Some(type_id) = self.resolve_with(&segments[..end], &path) else {
                continue;
            };
            let (dot, ident) = &segments[end - 1];
            // javac reports a package-qualified name at its last dot.
            let range = match dot {
                Some(dot) if end > 1 => {
                    TextRange::new(dot.text_range().start(), ident.text_range().end())
                }
                _ => ident.text_range(),
            };
            self.classify(type_id, range, direct);
            return;
        }
    }

    fn resolve(&self, segments: &[Segment], at: &SyntaxNode) -> Option<TypeId<'db>> {
        if segments.is_empty() {
            return None;
        }
        self.resolve_with(
            segments,
            &enclosing_class_path(self.db, self.import_map.file, at),
        )
    }

    fn resolve_with(&self, segments: &[Segment], path: &[SmolStr]) -> Option<TypeId<'db>> {
        let (last, qualifier) = segments.split_last()?;
        let type_ref = TypeRef::named(
            qualifier
                .iter()
                .map(|(_, ident)| Name::new(ident.text()))
                .collect::<Vec<_>>(),
            Name::new(last.1.text()),
        );
        vlie_resolve::resolve_type_ref_to_id_in_class_scope(
            self.db,
            &self.import_map,
            &type_ref,
            path,
        )
    }

    /// Whether annotation interface `type_id` is meta-annotated
    /// `@java.lang.annotation.Documented`.
    fn documented(&self, type_id: TypeId<'db>) -> bool {
        let decl = vlie_def::type_decl(self.db, type_id);
        if decl.kind(self.db) != DeclKind::AnnotationDecl {
            return false;
        }
        let DeclOrigin::Source(file) = type_id.origin(self.db) else {
            return decl.is_documented(self.db);
        };
        let Some(source) = self.db.lookup_file(file) else {
            return false;
        };
        let import_map = vlie_resolve::import_map::file_import_map(self.db, source);
        decl.annotations(self.db).iter().any(|annotation| {
            if annotation.name.as_str() != "Documented" {
                return false;
            }
            let type_ref = TypeRef::named(
                annotation.qualifier.clone().unwrap_or_default(),
                annotation.name.clone(),
            );
            vlie_resolve::resolve_type_ref_to_id(self.db, &import_map, &type_ref).is_some_and(
                |id| {
                    id.fqn(self.db)
                        .is_annotation(WellKnownAnnotation::Documented)
                },
            )
        })
    }

    /// Reports each of the four conditions `type_id`, named at `range`,
    /// meets; `direct` when it is a supertype named directly.
    fn classify(&mut self, type_id: TypeId<'db>, range: TextRange, direct: bool) {
        let db = self.db;
        let fqn = type_id.fqn(db);
        let package = fqn.package.as_str();
        match type_id.origin(db) {
            DeclOrigin::Source(file) => {
                let Some(source) = db.lookup_file(file) else {
                    return;
                };
                let Some(owner) = self.graph.owning_module_index(db, source) else {
                    return;
                };
                if owner == self.module {
                    let module = self.graph.modules[self.module].name.clone();
                    if !accessible(db, type_id, &fqn) {
                        if !direct {
                            self.report(
                                DiagnosticKind::ExportedApiTypeNotAccessible,
                                type_id,
                                &module,
                                range,
                            );
                        }
                        return;
                    }
                    let exports = self
                        .descriptor
                        .exports
                        .iter()
                        .map(|e| (e.package.as_str(), !e.targets.is_empty()));
                    match export_of(exports, package) {
                        Export::All => {}
                        Export::Qualified => self.report(
                            DiagnosticKind::ExportedApiTypeQualifiedExport,
                            type_id,
                            &module,
                            range,
                        ),
                        Export::None => self.report(
                            DiagnosticKind::ExportedApiTypeNotExported,
                            type_id,
                            &module,
                            range,
                        ),
                    }
                    return;
                }
                let other = &self.graph.modules[owner];
                let exports = other
                    .exports
                    .iter()
                    .map(|e| (e.package.as_str(), !e.targets.is_empty()));
                let qualified = export_of(exports, package) == Export::Qualified;
                let name = other.name.clone();
                self.other_module(type_id, &name, qualified, range);
            }
            DeclOrigin::Bytecode => {
                if let Some(jdk) = self.graph.jdk_module_of_package(package) {
                    let exports = jdk
                        .exports
                        .iter()
                        .map(|e| (e.package.as_str(), !e.targets.is_empty()));
                    let qualified = export_of(exports, package) == Export::Qualified;
                    let name = jdk.name.clone();
                    self.other_module(type_id, &name, qualified, range);
                    return;
                }
                // The archive is the one the file's compilation reads the
                // class from (ADR-0571).
                let Some(jar_index) = vlie_def::class_copy_from(db, self.import_map.file, type_id)
                    .map(|copy| copy.jar_index)
                else {
                    return;
                };
                // A module-path archive is the module the compilation's
                // options make it (ADR-0535).
                if let Some(module) = self.path_modules.of_archive(jar_index) {
                    let qualified = module.exports.as_ref().is_some_and(|exports| {
                        let exports = exports
                            .iter()
                            .map(|e| (e.package.as_str(), !e.targets.is_empty()));
                        export_of(exports, package) == Export::Qualified
                    });
                    let name = module.name.clone();
                    self.other_module(type_id, &name, qualified, range);
                    return;
                }
                // A class of the class path, where the compilation's options
                // make it the unnamed module, which exports nothing a named
                // module's client reads: javac's `checkVisible` finds no
                // `exports` of its package (`Check.checkLeaksNotAccessible`).
                if self.class_path_is_unnamed {
                    self.report_in(
                        DiagnosticKind::ExportedApiTypeNotExported,
                        type_id,
                        SmolStr::new("the unnamed module"),
                        range,
                    );
                    return;
                }
                let Some(jar) = jar_module_at(db, jar_index) else {
                    return;
                };
                // An automatic module exports every package.
                let qualified = jar.descriptor.as_ref().is_some_and(|d| {
                    let exports = d
                        .exports
                        .iter()
                        .map(|e| (e.package.as_str(), !e.targets.is_empty()));
                    export_of(exports, package) == Export::Qualified
                });
                self.other_module(type_id, &jar.name, qualified, range);
            }
            _ => {}
        }
    }

    /// A type of module `module`, other than the declaring one, whose
    /// package that module exports only to named modules when `qualified`.
    fn other_module(
        &mut self,
        type_id: TypeId<'db>,
        module: &SmolStr,
        qualified: bool,
        range: TextRange,
    ) {
        if qualified {
            self.report(
                DiagnosticKind::ExportedApiTypeQualifiedExport,
                type_id,
                module,
                range,
            );
        }
        if module == &self.graph.modules[self.module].name || module == "java.base" {
            return;
        }
        let reads = self.client_reads();
        if reads.complete && !reads.modules.contains(module) {
            self.report(
                DiagnosticKind::ExportedApiTypeNotRequiredTransitive,
                type_id,
                module,
                range,
            );
        }
    }

    fn client_reads(&mut self) -> &ClientReads {
        if self.client_reads.is_none() {
            let reads = client_reads(self.db, self.graph, self.descriptor, self.import_map.file);
            self.client_reads = Some(reads);
        }
        self.client_reads.as_ref().expect("computed above")
    }

    fn report(
        &mut self,
        kind: DiagnosticKind,
        type_id: TypeId<'db>,
        module: &SmolStr,
        range: TextRange,
    ) {
        if !self.enabled.contains(&kind) {
            return;
        }
        // `J25021`'s message names the module with its kind, because the
        // class path's unnamed module has no name.
        let module = if kind == DiagnosticKind::ExportedApiTypeNotExported {
            SmolStr::new(format!("module '{module}'"))
        } else {
            module.clone()
        };
        self.report_in(kind, type_id, module, range);
    }

    /// Reports `kind` for `type_id` at `range`, with `module` as the
    /// message names it.
    fn report_in(
        &mut self,
        kind: DiagnosticKind,
        type_id: TypeId<'db>,
        module: SmolStr,
        range: TextRange,
    ) {
        if !self.enabled.contains(&kind) {
            return;
        }
        let fqn = type_id.fqn(self.db);
        let mut name = fqn.package.to_string();
        for segment in fqn.class_path.iter() {
            if !name.is_empty() {
                name.push('.');
            }
            name.push_str(segment);
        }
        self.out.push(Diagnostic::with_args(
            kind,
            range,
            [
                SmolStr::new(kind_name(
                    vlie_def::type_decl(self.db, type_id).kind(self.db),
                )),
                SmolStr::new(name),
                module,
            ],
        ));
    }
}

/// javac's word for a type's kind; an annotation interface reads `class`.
fn kind_name(kind: DeclKind) -> &'static str {
    match kind {
        DeclKind::Interface | DeclKind::FunInterface => "interface",
        DeclKind::Enum => "enum",
        DeclKind::Record => "record",
        _ => "class",
    }
}

/// The modules a client of the module compiled against `descriptor` reads
/// through it. A module of an archive is the one the compilation of `from`
/// reads first under that name, in its class view's order (ADR-0571):
/// jetty's pool holds `jakarta.websocket` 2.0, whose descriptor requires no
/// `jakarta.websocket.client`, beside the 2.1 that `ee10` compiles against
/// and that requires it transitively.
fn client_reads(
    db: &dyn Db,
    graph: &ModuleGraph,
    descriptor: &Descriptor,
    from: vlie_common::FileId,
) -> ClientReads {
    let mut modules: FxHashSet<SmolStr> = FxHashSet::default();
    let mut complete = true;
    let mut stack: Vec<SmolStr> = descriptor
        .requires
        .iter()
        .filter(|r| r.transitive)
        .map(|r| r.name.clone())
        .collect();
    while let Some(name) = stack.pop() {
        if !modules.insert(name.clone()) {
            continue;
        }
        if let Some(node) = graph.by_name(&name) {
            stack.extend(
                node.requires
                    .iter()
                    .filter(|r| r.transitive)
                    .map(|r| r.name.clone()),
            );
        } else if let Some(jdk) = graph.jdk_module(&name) {
            stack.extend(
                jdk.requires
                    .iter()
                    .filter(|r| r.transitive)
                    .map(|r| r.name.clone()),
            );
        } else if let Some(jar) = super::archive_module_named(db, from, &name) {
            // An automatic module requires nothing transitively.
            if let Some(descriptor) = &jar.descriptor {
                stack.extend(
                    descriptor
                        .requires
                        .iter()
                        .filter(|r| r.transitive)
                        .map(|r| r.name.clone()),
                );
            }
        } else {
            complete = false;
        }
    }
    ClientReads { modules, complete }
}

/// The module the classpath JAR at `jar_index` is.
fn jar_module_at(db: &dyn Db, jar_index: u32) -> Option<Arc<vlie_stubs::JarModule>> {
    let classpath = db.classpath()?;
    let entry = classpath.jars(db).get(jar_index as usize)?;
    if !is_jar(&entry.path) {
        return None;
    }
    vlie_stubs::jar_module(db, entry.jar_id(db))
}

/// The components a record declaration's header declares.
fn record_components(decl: &SyntaxNode) -> Vec<SyntaxNode> {
    vlie_parser::ast::java::RecordDecl::cast(decl.clone())
        .into_iter()
        .flat_map(|record| record.components())
        .collect()
}

/// Whether a type declared in source, and each type enclosing it, is
/// `public` or `protected`, or a member of an interface.
fn accessible<'db>(db: &'db dyn Db, type_id: TypeId<'db>, fqn: &FqName) -> bool {
    let origin = type_id.origin(db);
    let mut interface_member = false;
    for depth in 1..=fqn.class_path.len() {
        let level = TypeId::new(
            db,
            origin.clone(),
            FqName::new(fqn.package.clone(), fqn.class_path[..depth].into()),
        );
        let decl = vlie_def::type_decl(db, level);
        let open = match decl.visibility(db) {
            Visibility::Public | Visibility::Protected => true,
            Visibility::PackagePrivate => interface_member,
            _ => false,
        };
        if !open {
            return false;
        }
        interface_member = matches!(
            decl.kind(db),
            DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
        );
    }
    true
}

/// Whether a member of a type is `public` or `protected`, or an interface
/// member that isn't `private`.
fn exposed(member: &SyntaxNode, interface: bool) -> bool {
    let modifiers: Vec<SyntaxKind> = member
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|m| m.children_with_tokens())
        .map(|t| t.kind())
        .collect();
    if modifiers
        .iter()
        .any(|k| matches!(k, SyntaxKind::PUBLIC_KW | SyntaxKind::PROTECTED_KW))
    {
        return true;
    }
    interface && !modifiers.contains(&SyntaxKind::PRIVATE_KW)
}

/// Whether `name` is a type parameter in scope at `node`.
fn is_type_variable(node: &SyntaxNode, name: &str) -> bool {
    node.ancestors()
        .flat_map(|a| a.children())
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
        .filter_map(|param| param.children().find(|c| c.kind() == SyntaxKind::NAME))
        .any(|n| {
            n.children_with_tokens()
                .filter_map(|t| t.into_token())
                .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == name)
        })
}

/// One segment of a written name: its identifier and the dot before it.
type Segment = (Option<SyntaxToken>, SyntaxToken);

/// The name segments, type-argument lists and type-use annotations of a
/// class type, its qualifier's included.
fn flatten_class_type(
    node: &SyntaxNode,
    segments: &mut Vec<Segment>,
    args: &mut Vec<SyntaxNode>,
    annotations: &mut Vec<SyntaxNode>,
) {
    // Each qualifier frame keeps its own pending dot; resuming its parent
    // must not carry a child's dot into the parent's following segment.
    let mut frames = vec![(node.children_with_tokens(), None::<SyntaxToken>)];
    while let Some((children, dot)) = frames.last_mut() {
        let Some(child) = children.next() else {
            frames.pop();
            continue;
        };
        match child {
            NodeOrToken::Node(n) => match n.kind() {
                SyntaxKind::NAME_REF => {
                    if let Some(ident) = ident_of(&n) {
                        segments.push((dot.take(), ident));
                    }
                }
                SyntaxKind::CLASS_TYPE => frames.push((n.children_with_tokens(), None)),
                SyntaxKind::TYPE_ARG_LIST => args.push(n),
                SyntaxKind::ANNOTATION => annotations.push(n),
                _ => {}
            },
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::IDENT => segments.push((dot.take(), t)),
                SyntaxKind::DOT => *dot = Some(t),
                _ => {}
            },
        }
    }
}

/// The name segments an annotation's type is written with.
fn name_segments_of_annotation(node: &SyntaxNode) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut dot = None;
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(ident) = ident_of(&n) {
                    segments.push((dot.take(), ident));
                }
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                segments.push((dot.take(), t));
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::DOT => dot = Some(t),
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::ARG_LIST => break,
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_PAREN => break,
            _ => {}
        }
    }
    segments
}

/// The name segments of an expression naming a type, such as a class
/// literal's operand, in source order.
fn name_segments(node: &SyntaxNode) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut dot = None;
    for token in node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
    {
        match token.kind() {
            SyntaxKind::IDENT => segments.push((dot.take(), token)),
            SyntaxKind::DOT => dot = Some(token),
            _ => {}
        }
    }
    segments
}

fn ident_of(name_ref: &SyntaxNode) -> Option<SyntaxToken> {
    name_ref
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The qualified class-type walk preserves segments and their dots even
    /// on a tree deeper than the parser's nesting budget.
    #[test]
    fn deep_class_type_qualifiers_use_a_worklist() {
        const DEPTH: usize = 10_000;
        let green = std::thread::Builder::new()
            .stack_size(vlie_common::depth::stack_size())
            .spawn(|| {
                let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
                let mut builder = rowan::GreenNodeBuilder::new();
                for _ in 0..DEPTH {
                    builder.start_node(raw(SyntaxKind::CLASS_TYPE));
                }
                builder.token(raw(SyntaxKind::IDENT), "a");
                builder.finish_node();
                for _ in 1..DEPTH {
                    builder.token(raw(SyntaxKind::DOT), ".");
                    builder.token(raw(SyntaxKind::IDENT), "b");
                    builder.finish_node();
                }
                builder.finish()
            })
            .unwrap()
            .join()
            .unwrap();
        let green = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let root = SyntaxNode::new_root(green.clone());
                let mut segments = Vec::new();
                let mut args = Vec::new();
                let mut annotations = Vec::new();
                flatten_class_type(&root, &mut segments, &mut args, &mut annotations);
                assert_eq!(segments.len(), DEPTH);
                assert!(segments[0].0.is_none());
                assert_eq!(segments[0].1.text(), "a");
                assert!(segments[1..].iter().all(|(dot, ident)| {
                    dot.as_ref().is_some_and(|dot| dot.text() == ".") && ident.text() == "b"
                }));
                assert!(args.is_empty() && annotations.is_empty());
                drop(segments);
                drop(root);
                green
            })
            .unwrap()
            .join()
            .unwrap();
        // Rowan's green-tree destruction still needs the analysis stack.
        std::thread::Builder::new()
            .stack_size(vlie_common::depth::stack_size())
            .spawn(move || drop(green))
            .unwrap()
            .join()
            .unwrap();
    }
}

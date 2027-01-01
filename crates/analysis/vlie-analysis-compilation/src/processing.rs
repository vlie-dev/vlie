// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The annotation processing diagnostics javac reports before any processor
//! runs, decided from a compilation's options, its class path's service
//! entries and the processors' class files.
//!
//! javac's `JavaCompiler.initProcessAnnotations` asks whether at least one
//! processor is available, which loads the first processor `-processor`
//! names, or the first the service loader finds; `NameProcessIterator`
//! reports a class that isn't a `Processor` or that it can't instantiate
//! and stops. javac's `initProcessorLoader` loads processors, and
//! `BasicJavacTask.initPlugins` plugins, from the processor path when one is
//! given and from the class path otherwise, through a class loader whose
//! parent serves the platform's classes first; `Loader` reads the same
//! places. A processor module path loads through the module system, which
//! these checks don't model, so they read nothing there.
//!
//! `JavacProcessingEnvironment.ProcessorState` then checks what each
//! processor it initializes supports. For a processor that inherits
//! `AbstractProcessor`'s `getSupported*` methods, the answer is its class's
//! `@SupportedSourceVersion`, `@SupportedAnnotationTypes` and
//! `@SupportedOptions`, which the stub reader keeps; for one that overrides
//! a method, only running it tells, and the build's capture answers. Each answer this module gives is recorded as decided, so the
//! capture's entry for the same processor and key gives way to it.

use std::ops::ControlFlow;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_binary_declarations::{
    ClassKind, ClassStub, MemberKind, Modality, ProcessorSupport, TypeRef, Visibility,
};
use vlie_declaration_index::ClassViewKey;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{Db, JavacOptions};

/// The processor interface, which names the service a processor provides.
const PROCESSOR: &str = "javax.annotation.processing.Processor";

/// The class whose `getSupported*` methods read the `@Supported*`
/// annotations.
const ABSTRACT_PROCESSOR: &str = "javax.annotation.processing.AbstractProcessor";

/// What javac's processor discovery finds for one compilation.
#[derive(Debug, Default)]
pub(crate) struct Processing {
    /// Each finding, as a code and its arguments.
    pub findings: Vec<(DiagnosticKind, Vec<SmolStr>)>,
    /// The answers decided from class files, each a code and the processor
    /// it is about, `None` for one about the whole compilation: a captured
    /// entry of the same code and processor is stale beside it.
    pub decided: Vec<(DiagnosticKind, Option<SmolStr>)>,
    /// Whether javac runs annotation processing, `initProcessAnnotations`'s
    /// `processAnnotations`, or `None` where the processors come from a path
    /// the model doesn't hold.
    pub runs: Option<bool>,
}

/// `JavaCompiler.processAnnotations`'s checks of the class names given as
/// operands: with no processing, the names are rejected
/// (`proc.no.explicit.annotation.processing.requested`); with processing,
/// each must name a class, or under `-XDprocess.packages` a package, and a
/// package with no class is only warned about (`resolveBinaryNameOrIdent`).
/// A name with a module is left alone, because the model records no module
/// a name like it is looked up in.
pub(crate) fn operand_findings(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    javac: &JavacOptions,
    runs: Option<bool>,
) -> Vec<(DiagnosticKind, Vec<SmolStr>)> {
    let mut out = Vec::new();
    if javac.class_names.is_empty() {
        return out;
    }
    match runs {
        Some(false) => out.push((
            DiagnosticKind::ProcClassNamesWithoutProcessing,
            vec![SmolStr::from(javac.class_names.join(", "))],
        )),
        Some(true) => {
            let mut names = javac
                .class_names
                .iter()
                .filter(|n| !n.contains('/'))
                .peekable();
            if names.peek().is_none() {
                return out;
            }
            let sources = vlie_declaration_index::workspace_type_index(db);
            let classes = db
                .classpath()
                .map(|cp| vlie_library_index::classpath_class_index(db, cp));
            let view = vlie_declaration_index::class_view(db, view);
            let in_archive = |binary: &str| {
                classes.as_ref().is_some_and(|index| {
                    index
                        .copies(binary)
                        .any(|copy| view.as_ref().is_none_or(|v| !v.hides(copy.jar_index)))
                })
            };
            for name in names {
                if class_exists(&sources, in_archive, name) {
                    continue;
                }
                // `attribIdent` gives a package for a name that is no class.
                if !javac.hidden.process_packages {
                    out.push((DiagnosticKind::ProcCantFindClass, vec![name.clone()]));
                } else if !vlie_declaration_index::package_exists(
                    db,
                    vlie_core::Language::Java,
                    name,
                ) {
                    out.push((DiagnosticKind::ProcPackageDoesNotExist, vec![name.clone()]));
                }
            }
        }
        None => {}
    }
    out
}

/// Whether `name` may name a class in the workspace or on the class path,
/// as a binary name (`ClassFinder.loadClass`) or as a canonical one. A name
/// whose leading segments name a top-level class counts, whether or not the
/// rest names a member class of it, so a name is reported only when no
/// class it could name exists. A class file counts when an archive the
/// compilation `view` names reads holds it.
fn class_exists(
    sources: &vlie_declaration_index::TypeIndex<'_>,
    in_archive: impl Fn(&str) -> bool,
    name: &str,
) -> bool {
    // A dot can end either a package or a class name. A dollar can
    // separate a binary member name, but it is also an identifier
    // character, so it never moves the package boundary.
    let mut package = "";
    let mut start = 0;
    for (end, separator) in name.match_indices(['.', '$']).chain([(name.len(), "")]) {
        if end > start
            && (!sources.lookup(package, &name[start..end]).is_empty() || in_archive(&name[..end]))
        {
            return true;
        }
        if separator == "." {
            package = &name[..end];
            start = end + 1;
        }
    }
    false
}

/// What javac's processor discovery finds for a compilation with `javac`,
/// compiled at source level `source`, or nothing where the processors come
/// from a path the model doesn't hold. The class path is the one the
/// compilation `view` names reads, in its order.
pub(crate) fn diagnose(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    javac: &JavacOptions,
    source: Option<u32>,
) -> Processing {
    let mut out = Processing::default();
    // `initProcessAnnotations`: no processing under `-proc:none` or without
    // an explicit request; `-Xprint` runs javac's own printing processor in
    // place of any other; a processor path's archives aren't in the model.
    if javac.proc.as_deref() == Some("none") || !javac.requests_processing() {
        out.runs = Some(false);
        return out;
    }
    if javac.xprint {
        out.runs = Some(true);
        return out;
    }
    let Some(loader) = Loader::of(db, view, javac) else {
        return out;
    };
    // `JavacProcessingEnvironment`'s iterators: the named processors in
    // order, or the loader's providers.
    let providers;
    let names = match &javac.processors {
        Some(names) => names,
        None => {
            providers = loader.providers(db, PROCESSOR);
            &providers
        }
    };
    // A service file's provider is loaded by `ServiceLoader`, whose
    // `ServiceConfigurationError` javac's `ServiceIterator` reports as
    // `proc.bad.config.file`; a `-processor` name is loaded by
    // `NameProcessIterator`, which has keys of its own.
    let from_service = javac.processors.is_none();
    let mut available = None;
    if let Some(first) = names.first() {
        match loader.class_stub(db, first) {
            // `proc.processor.not.found`, and a service provider's `Provider
            // not found`, read a class the loader doesn't hold, which a
            // class path the model maps to source may still give; it loads
            // nothing here.
            None => {}
            Some(stub) => match is_processor(&stub, |name| loader.class_stub(db, name)) {
                Some(false) if from_service => out.findings.push((
                    DiagnosticKind::ProcessorBadConfigFile,
                    vec![
                        first.clone(),
                        SmolStr::new("it isn't a subtype of the service"),
                    ],
                )),
                Some(false) => out
                    .findings
                    .push((DiagnosticKind::ProcessorWrongType, vec![first.clone()])),
                Some(true) if from_service && !instantiable(&stub) => out.findings.push((
                    DiagnosticKind::ProcessorBadConfigFile,
                    vec![
                        first.clone(),
                        SmolStr::new(service_instantiation_failure(&stub)),
                    ],
                )),
                Some(true) if !instantiable(&stub) => out.findings.push((
                    DiagnosticKind::ProcessorCantInstantiate,
                    vec![first.clone()],
                )),
                Some(true) => available = Some(stub),
                // A supertype the loader doesn't hold: unknown.
                None => return out,
            },
        }
    }
    // `ServiceIterator` throws `Abort` after the report: javac checks
    // nothing more about processing.
    if out
        .findings
        .iter()
        .any(|(kind, _)| *kind == DiagnosticKind::ProcessorBadConfigFile)
    {
        return out;
    }
    out.runs = Some(available.is_some());
    let Some(first) = available else {
        // `JavaCompiler.processAnnotations` with no processor available.
        if javac.proc.as_deref() == Some("only") {
            out.findings
                .push((DiagnosticKind::ProcOnlyWithoutProcessors, Vec::new()));
        }
        return out;
    };
    let Some(source) = source else {
        return out;
    };
    let processors = std::iter::once(Some(supported(db, &loader, &first))).chain(
        names[1..].iter().map(|name| {
            loader
                .class_stub(db, name)
                .filter(|stub| {
                    is_processor(stub, |name| loader.class_stub(db, name)) == Some(true)
                        && instantiable(stub)
                })
                .map(|stub| supported(db, &loader, &stub))
        }),
    );
    check_processors(javac, names, processors, source, &mut out);
    out
}

/// Javac initializes processors in order until one could claim a round's
/// annotations. Later processors can still affect unmatched options, so
/// read them only while there are options left to decide.
fn check_processors(
    javac: &JavacOptions,
    names: &[SmolStr],
    processors: impl IntoIterator<Item = Option<Supported>>,
    source: u32,
    out: &mut Processing,
) {
    let mut pending: FxHashSet<&str> = javac
        .processor_options
        .iter()
        .map(SmolStr::as_str)
        .collect();
    let mut decide_options = !pending.is_empty();
    let mut initialized = true;
    for (index, (name, processor)) in names.iter().zip(processors).enumerate() {
        let Some(processor) = processor else {
            // An unknown processor could support any remaining option.
            return;
        };
        let matching = if initialized {
            check_processor(name, &processor, source, out)
        } else {
            None
        };
        initialized = matching == Some(Pattern::None);
        if decide_options && !pending.is_empty() {
            // Javac calls the first processor if it accepts every annotation.
            // Any other possible match depends on what processors claim.
            let first_called = index == 0 && matching == Some(Pattern::All);
            decide_options = processor.options.as_ref().is_some_and(|options| {
                if first_called {
                    for option in options {
                        pending.remove(option.as_str());
                    }
                    true
                } else {
                    !options
                        .iter()
                        .any(|option| pending.contains(option.as_str()))
                }
            });
        }
        if !initialized && (!decide_options || pending.is_empty()) {
            break;
        }
    }
    if decide_options {
        let unmatched = javac
            .processor_options
            .iter()
            .map(SmolStr::as_str)
            .filter(|key| pending.remove(*key))
            .collect::<Vec<_>>();
        if !unmatched.is_empty() {
            out.findings.push((
                DiagnosticKind::ProcessorUnmatchedOptions,
                vec![SmolStr::from(format!(
                    "No annotation processor of this compilation supports the options [{}], so javac passes them to none. Drop them, or add the processor that reads them.",
                    unmatched.join(", ")
                ))],
            ));
        }
        out.decided
            .push((DiagnosticKind::ProcessorUnmatchedOptions, None));
    }
}

/// What a processor supports, where `AbstractProcessor`'s method answers
/// from the class's annotations; `None` where the processor overrides the
/// method, so only running it tells.
#[derive(Debug, Default)]
struct Supported {
    source_version: Option<SmolStr>,
    annotation_types: Option<Vec<SmolStr>>,
    options: Option<Vec<SmolStr>>,
}

/// The answers of `stub`'s `getSupported*` methods that its class file
/// decides: each method it inherits from `AbstractProcessor` untouched.
fn supported(db: &dyn Db, loader: &Loader<'_>, stub: &Arc<ClassStub>) -> Supported {
    let inherited = |method: &str| inherits_from_abstract_processor(db, loader, stub, method);
    let ProcessorSupport {
        source_version,
        annotation_types,
        options,
    } = stub.processor_support.clone();
    Supported {
        // `AbstractProcessor.getSupportedSourceVersion` gives `RELEASE_6`
        // when the class carries no `@SupportedSourceVersion`.
        source_version: inherited("getSupportedSourceVersion")
            .then(|| source_version.unwrap_or_else(|| SmolStr::new("RELEASE_6"))),
        annotation_types: inherited("getSupportedAnnotationTypes")
            .then(|| annotation_types.unwrap_or_default()),
        options: inherited("getSupportedOptions").then(|| options.unwrap_or_default()),
    }
}

/// Whether `stub` reaches `AbstractProcessor` through its superclasses with
/// none of them declaring `method()`.
fn inherits_from_abstract_processor(
    db: &dyn Db,
    loader: &Loader<'_>,
    stub: &Arc<ClassStub>,
    method: &str,
) -> bool {
    let inherits = along_superclasses(db, loader, stub.clone(), |class| {
        if declares_no_argument_method(class, method) {
            ControlFlow::Break(false)
        } else if class.superclass.as_ref().and_then(type_name).as_deref()
            == Some(ABSTRACT_PROCESSOR)
        {
            ControlFlow::Break(true)
        } else {
            ControlFlow::Continue(())
        }
    });
    inherits == Some(true)
}

/// Whether `class` itself declares `method()`.
fn declares_no_argument_method(class: &ClassStub, method: &str) -> bool {
    class.members.iter().any(|m| {
        m.name == method
            && matches!(m.kind, MemberKind::Method { .. })
            && m.signature.param_types.is_empty()
    })
}

/// What `visit` breaks with on `first` or the nearest of its superclasses,
/// as `loader` loads them, or `None` when the chain ends first. A class
/// file can name itself among its superclasses, which ends the chain too.
fn along_superclasses<T>(
    db: &dyn Db,
    loader: &Loader<'_>,
    first: Arc<ClassStub>,
    mut visit: impl FnMut(&ClassStub) -> ControlFlow<T>,
) -> Option<T> {
    let mut seen = FxHashSet::default();
    let mut class = first;
    loop {
        if let ControlFlow::Break(found) = visit(&class) {
            return Some(found);
        }
        let superclass = class.superclass.as_ref().and_then(type_name)?;
        let next = loader.class_stub(db, &superclass)?;
        if !seen.insert(superclass) {
            return None;
        }
        class = next;
    }
}

/// `ProcessorState`'s checks of one initialized processor: its source
/// version against the compilation's (`checkSourceVersionCompatibility`),
/// and its supported annotation types (`importStringToPattern` and the
/// wildcard check).
fn check_processor(
    name: &SmolStr,
    processor: &Supported,
    source: u32,
    out: &mut Processing,
) -> Option<Pattern> {
    if let Some(version) = &processor.source_version {
        let release = version
            .strip_prefix("RELEASE_")
            .and_then(|n| n.parse::<u32>().ok());
        if release.is_some_and(|r| r < source) {
            out.findings.push((
                DiagnosticKind::ProcessorIncompatibleSourceVersion,
                vec![SmolStr::from(format!(
                    "Annotation processor '{name}' supports source version {version}, older than source level {source} of this compilation, so it may not read every construct of the code. Update the processor, or its @SupportedSourceVersion."
                ))],
            ));
        }
        out.decided.push((
            DiagnosticKind::ProcessorIncompatibleSourceVersion,
            Some(name.clone()),
        ));
    }
    let types = processor.annotation_types.as_deref()?;
    let mut matching = Pattern::None;
    let mut count = 0;
    for string in supported_strings(types, source) {
        count += 1;
        match pattern(string) {
            Pattern::All => matching = Pattern::All,
            Pattern::Some if matching == Pattern::None => matching = Pattern::Some,
            Pattern::Some => {}
            Pattern::None => {
                out.findings.push((
                    DiagnosticKind::ProcessorMalformedSupportedString,
                    vec![SmolStr::from(format!(
                        "Annotation processor '{name}' lists '{string}' among its supported annotation types, which isn't a valid name or pattern, so it matches nothing. Correct the entry."
                    ))],
                ));
            }
        }
    }
    if matching == Pattern::All && count > 1 {
        out.findings.push((
            DiagnosticKind::ProcessorRedundantTypesWithWildcard,
            vec![SmolStr::from(format!(
                "Annotation processor '{name}' supports '*', which matches every annotation, so its other supported annotation types are redundant. Drop them, or drop '*'."
            ))],
        ));
    }
    out.decided.push((
        DiagnosticKind::ProcessorMalformedSupportedString,
        Some(name.clone()),
    ));
    out.decided.push((
        DiagnosticKind::ProcessorRedundantTypesWithWildcard,
        Some(name.clone()),
    ));
    Some(matching)
}

/// Distinct annotation patterns in declaration order. At source level
/// 8, AbstractProcessor strips module prefixes before deduplication.
fn supported_strings(types: &[SmolStr], source: u32) -> impl Iterator<Item = &str> {
    let mut seen = FxHashSet::default();
    types
        .iter()
        .map(move |string| match string.split_once('/') {
            Some((_, rest)) if source <= 8 => rest,
            _ => string.as_str(),
        })
        .filter(move |s| seen.insert(*s))
}

/// What a supported annotation type string matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pattern {
    /// Every name: `*`.
    All,
    /// Some names.
    Some,
    /// No name: a malformed string, which `warnAndNoMatches` maps to a
    /// pattern that matches nothing.
    None,
}

/// How JavacProcessingEnvironment.importStringToPattern reads one name.
fn pattern(s: &str) -> Pattern {
    if s == "*" {
        return Pattern::All;
    }
    let package = match s.split_once('/') {
        Some((module, _)) if !vlie_salsa::is_java_name(module) => {
            return Pattern::None;
        }
        Some((_, package)) => package,
        None => s,
    };
    if valid_import_string(package) {
        Pattern::Some
    } else {
        Pattern::None
    }
}

/// `MatchingUtils.isValidImportString`: `*`, or dot-separated identifiers
/// with an optional `.*` at the end.
fn valid_import_string(s: &str) -> bool {
    if s == "*" {
        return true;
    }
    let names = match s.find('*') {
        Some(at) if at + 1 == s.len() && at > 0 => match s.strip_suffix(".*") {
            Some(names) => names,
            None => return false,
        },
        Some(_) => return false,
        None => s,
    };
    names.split('.').all(vlie_core::is_java_identifier)
}

/// The binary name a supertype reference names.
fn type_name(ty: &TypeRef) -> Option<SmolStr> {
    match ty {
        TypeRef::Single(name) => Some(name.clone()),
        TypeRef::Generic { base, .. } => Some(base.clone()),
        _ => None,
    }
}

/// Where javac's processor class loader reads processors and plugins from
/// for one compilation (`JavacProcessingEnvironment.initProcessorLoader`):
/// the processor path when the options give one, else the class path of
/// the compilation `view` names.
pub(crate) struct Loader<'db> {
    view: ClassViewKey<'db>,
    /// The processor path's archives in order, `None` to read the class
    /// path.
    processor_path: Option<Vec<vlie_salsa::JarEntry>>,
}

impl<'db> Loader<'db> {
    /// The loader of the compilation `view` names with `javac`, or `None`
    /// where the model can't tell what it reads: a processor module path,
    /// which javac reads through the module system, or a processor path
    /// with an entry no archive was read from.
    pub(crate) fn of(db: &dyn Db, view: ClassViewKey<'db>, javac: &JavacOptions) -> Option<Self> {
        if javac.processor_module_path {
            return None;
        }
        let processor_path = match &javac.processor_path {
            Some(_) => Some(db.compiler_options()?.processor_path_archives(db, javac)?),
            None => None,
        };
        Some(Self {
            view,
            processor_path,
        })
    }

    /// The providers of `service` the `META-INF/services` entries of the
    /// loader's archives list, in its search order, as `ServiceLoader`
    /// reads them.
    pub(crate) fn providers(&self, db: &dyn Db, service: &str) -> Vec<SmolStr> {
        match &self.processor_path {
            Some(archives) => archive_providers(db, archives, service),
            None => class_path_providers(db, self.view, service),
        }
    }

    /// The class file of `binary_name` the loader loads. A processor path's
    /// `URLClassLoader` asks its parent first, javac's own loader, which
    /// serves the platform's classes and never the class path's, and then
    /// reads the processor path in order (`BaseFileManager.getClassLoader`).
    fn class_stub(&self, db: &dyn Db, binary_name: &str) -> Option<Arc<ClassStub>> {
        let Some(archives) = &self.processor_path else {
            return class_stub(db, self.view, binary_name);
        };
        if let Some(stub) = class_file(db, self.view, binary_name, |entry| entry.jdk_platform) {
            return Some(stub);
        }
        archives.iter().find_map(|entry| {
            let jar = entry.jar_id(db);
            let path = SmolStr::new(
                vlie_library_index::jar_class_index(db, jar).class_path_for(binary_name)?,
            );
            vlie_library_index::lookup_class_stub(db, jar, vlie_salsa::InternedPath::new(db, path))
                .filter(|stub| !stub.parse_failed())
        })
    }
}

/// The providers of `service` the `META-INF/services` entries of the
/// archives the compilation `view` names reads list, in its search order,
/// as `ServiceLoader` reads its class path.
fn class_path_providers(db: &dyn Db, view: ClassViewKey<'_>, service: &str) -> Vec<SmolStr> {
    let Some(classpath) = db.classpath() else {
        return Vec::new();
    };
    let jars = classpath.jars(db);
    let archives = vlie_declaration_index::archives_in(db, view)
        .into_iter()
        .filter_map(|index| jars.get(index as usize));
    archive_providers(db, archives, service)
}

/// The providers of `service` that `archives` list, in order. A provider
/// counts where an archive lists it first, as `ServiceLoader` loads each
/// class name once.
fn archive_providers<'a>(
    db: &dyn Db,
    archives: impl IntoIterator<Item = &'a vlie_salsa::JarEntry>,
    service: &str,
) -> Vec<SmolStr> {
    let mut seen = FxHashSet::default();
    archives
        .into_iter()
        .flat_map(|entry| vlie_library_index::service_providers(db, entry.jar_id(db), service))
        .filter(|provider| seen.insert(provider.clone()))
        .collect()
}

/// The name `binary_name`'s `getName()` returns where its class file, as
/// `loader` loads it, gives it: the constant its own method, or the nearest
/// superclass's, returns.
pub(crate) fn constant_name(
    db: &dyn Db,
    loader: &Loader<'_>,
    binary_name: &str,
) -> Option<SmolStr> {
    let first = loader.class_stub(db, binary_name)?;
    along_superclasses(db, loader, first, |class| match &class.constant_name {
        Some(name) => ControlFlow::Break(Some(name.clone())),
        None if declares_no_argument_method(class, "getName") => ControlFlow::Break(None),
        None => ControlFlow::Continue(()),
    })
    .flatten()
}

/// The class file of the class `binary_name` as the compilation `view`
/// names reads it: the copy its search order finds first.
fn class_stub(db: &dyn Db, view: ClassViewKey<'_>, binary_name: &str) -> Option<Arc<ClassStub>> {
    class_file(db, view, binary_name, |_| true)
}

/// [`class_stub`] when `serves` accepts the archive that copy is in.
fn class_file(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    binary_name: &str,
    serves: impl FnOnce(&vlie_salsa::JarEntry) -> bool,
) -> Option<Arc<ClassStub>> {
    let classpath = db.classpath()?;
    let location = vlie_declaration_index::class_copy_named(db, view, binary_name)?;
    let entry = classpath
        .jars(db)
        .get(location.jar_index as usize)
        .filter(|entry| serves(entry))?;
    let path = vlie_salsa::InternedPath::new(db, location.class_path);
    vlie_library_index::lookup_class_stub(db, entry.jar_id(db), path)
        .filter(|stub| !stub.parse_failed())
}

/// Whether `stub` implements `javax.annotation.processing.Processor`, or
/// `None` when `load` doesn't have a supertype. The first supertype in
/// declaration order that decides does so, and each is read once, since
/// interfaces can share supertypes at every level.
fn is_processor(stub: &ClassStub, load: impl Fn(&str) -> Option<Arc<ClassStub>>) -> Option<bool> {
    let supertypes = |class: &ClassStub| -> Vec<SmolStr> {
        let named = class.superclass.iter().chain(&class.interfaces);
        named.filter_map(type_name).collect()
    };
    let mut seen = FxHashSet::default();
    let mut pending = supertypes(stub);
    pending.reverse();
    while let Some(name) = pending.pop() {
        if name == PROCESSOR {
            return Some(true);
        }
        if name == "java.lang.Object" || !seen.insert(name.clone()) {
            continue;
        }
        pending.extend(supertypes(&*load(&name)?).into_iter().rev());
    }
    Some(false)
}

/// Whether javac's `processorClass.getConstructor().newInstance()` can
/// create the class: a public, concrete class with a public constructor that
/// takes nothing. A constructor that throws is beyond what a class file
/// tells.
fn instantiable(stub: &ClassStub) -> bool {
    stub.visibility == Visibility::Public
        && stub.kind == ClassKind::Class
        && stub.modality != Modality::Abstract
        && stub.members.iter().any(|m| {
            matches!(m.kind, MemberKind::Constructor { .. })
                && m.visibility == Visibility::Public
                && m.signature.param_types.is_empty()
        })
}

/// Why `ServiceLoader` can't create the processor `stub`, a subtype of the
/// service that [`instantiable`] rejects: `getConstructor()` finds no public
/// constructor that takes nothing, or `newInstance` fails on a class that
/// isn't public or is abstract.
fn service_instantiation_failure(stub: &ClassStub) -> &'static str {
    let public_no_arg = stub.members.iter().any(|m| {
        matches!(m.kind, MemberKind::Constructor { .. })
            && m.visibility == Visibility::Public
            && m.signature.param_types.is_empty()
    });
    if public_no_arg {
        "it can't be instantiated"
    } else {
        "it has no public constructor that takes no argument"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A compilation's service providers are those of the archives it reads,
    /// in its order: `main` never reads the archive only `test` lists, and
    /// `test` reads its own first, while a read no compilation makes takes
    /// the pool. A provider that two archives list counts once, as
    /// `ServiceLoader` loads it once.
    #[test]
    fn a_compilation_finds_the_providers_its_own_class_path_lists() {
        use std::collections::BTreeMap;

        use salsa::Setter as _;

        let root = std::env::temp_dir().join(format!("vlie-providers-{}", std::process::id()));
        let archive = |name: &str, provider: &str| {
            let dir = root.join(name);
            let services = dir.join("META-INF/services");
            std::fs::create_dir_all(&services).unwrap();
            std::fs::write(services.join(PROCESSOR), format!("{provider}\n")).unwrap();
            let mut hash = [0u8; 16];
            hash[..name.len()].copy_from_slice(name.as_bytes());
            hash[15] = std::process::id() as u8;
            vlie_salsa::JarEntry::new(dir, hash)
        };
        let (shared, tests_only) = (
            archive("shared", "a.Shared"),
            archive("tests", "b.Test\na.Shared"),
        );
        let (shared_path, tests_path) = (shared.path.clone(), tests_only.path.clone());
        let mut db = vlie_salsa::TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![shared, tests_only]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, main_file) = db.add_java("class A {}");
        let (_, test_file) = db.add_java("class ATest {}");
        db.seal_workspace();
        let id = |name: &str| vlie_salsa::CompilationId {
            module: ":m".into(),
            name: name.into(),
        };
        let compilation = |archives: Vec<std::path::PathBuf>| vlie_salsa::Compilation {
            archives: Some(Arc::from(archives)),
            depends_on: Vec::new(),
            platform: None,
            patches: Default::default(),
            ..Default::default()
        };
        let by_file = BTreeMap::from([(main_file, id("main")), (test_file, id("test"))]);
        let compilations = BTreeMap::from([
            (id("main"), compilation(vec![shared_path.clone()])),
            (
                id("test"),
                compilation(vec![tests_path.clone(), shared_path]),
            ),
        ]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);
        let providers = |db: &vlie_salsa::TestDb, name: Option<&str>| {
            let db = db.db();
            let view = name.map_or(ClassViewKey::POOL, |name| {
                ClassViewKey::of_compilation(db, id(name))
            });
            class_path_providers(db, view, PROCESSOR)
        };
        assert_eq!(providers(&db, Some("main")), strings(&["a.Shared"]));
        assert_eq!(
            providers(&db, Some("test")),
            strings(&["b.Test", "a.Shared"])
        );
        assert_eq!(providers(&db, None), strings(&["a.Shared", "b.Test"]));

        // A model that lists the other archive for `main` gives its providers.
        input.set_compilations(db.db_mut()).to(BTreeMap::from([(
            id("main"),
            compilation(vec![tests_path]),
        )]));
        assert_eq!(
            providers(&db, Some("main")),
            strings(&["b.Test", "a.Shared"])
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// The interfaces of a processor can share supertypes at every level, so
    /// a walk that reads one again on each path doubles at each level.
    #[test]
    fn shared_supertypes_are_read_once() {
        use std::cell::Cell;

        const LEVELS: usize = 60;
        let class = |interfaces: &[String]| ClassStub {
            interfaces: interfaces
                .iter()
                .map(|name| TypeRef::Single(SmolStr::new(name)))
                .collect(),
            ..ClassStub::default()
        };
        let loads = Cell::new(0);
        let load = |top: &'static str| {
            let loads = &loads;
            move |name: &str| {
                loads.set(loads.get() + 1);
                let level: usize = name[1..].parse().ok()?;
                let next = if level + 1 == LEVELS {
                    vec![top.to_owned()]
                } else {
                    vec![format!("a{}", level + 1), format!("b{}", level + 1)]
                };
                Some(Arc::new(class(&next)))
            }
        };
        let first = class(&["a0".to_owned(), "b0".to_owned()]);

        assert_eq!(is_processor(&first, load("java.lang.Object")), Some(false));
        assert_eq!(loads.get(), 2 * LEVELS);
        assert_eq!(is_processor(&first, load(PROCESSOR)), Some(true));
        assert_eq!(is_processor(&first, load("missing")), None);
    }

    fn strings(values: &[&str]) -> Vec<SmolStr> {
        values.iter().copied().map(SmolStr::new).collect()
    }

    #[test]
    fn a_supported_string_is_a_pattern_as_javac_reads_it() {
        let read = |values: &[&str], source| {
            supported_strings(&strings(values), source)
                .map(pattern)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read(&["*", "a.B", "a.*", "m/a.B"], 25),
            [Pattern::All, Pattern::Some, Pattern::Some, Pattern::Some]
        );
        assert_eq!(
            read(&["java.lang.*,javx.lang.*", "a*", "a.*.b", "class/a.B"], 25),
            [Pattern::None; 4]
        );
        // A currency sign starts a Java identifier, and a circled letter,
        // which Rust calls alphabetic, doesn't.
        assert_eq!(
            read(&["\u{20ac}.Price", "\u{24b6}.B"], 25),
            [Pattern::Some, Pattern::None]
        );
        // At source level 8 the module prefix is stripped before the check.
        assert_eq!(read(&["class/a.B"], 8), [Pattern::Some]);
        assert_eq!(
            supported_strings(&strings(&["m/*", "*"]), 8).collect::<Vec<_>>(),
            ["*"]
        );
    }

    #[test]
    fn an_option_is_unmatched_only_where_no_processor_can_read_it() {
        let javac = JavacOptions::parse(&["-AunknownOption=123".to_string()]);
        let wildcard = || Supported {
            source_version: None,
            annotation_types: Some(strings(&["*"])),
            options: Some(strings(&["supportedOption"])),
        };
        let mut out = Processing::default();
        check_processors(&javac, &strings(&["P"]), [Some(wildcard())], 25, &mut out);
        assert_eq!(out.findings.len(), 1);
        assert!(out.findings[0].1[0].contains("[unknownOption]"));

        let reads = JavacOptions::parse(&["-AsupportedOption".to_string()]);
        let mut out = Processing::default();
        check_processors(&reads, &strings(&["P"]), [Some(wildcard())], 25, &mut out);
        assert!(out.findings.is_empty());
        assert!(
            out.decided
                .contains(&(DiagnosticKind::ProcessorUnmatchedOptions, None))
        );

        // A processor that overrides `getSupportedOptions` may read it.
        let overriding = Supported {
            options: None,
            ..wildcard()
        };
        let mut out = Processing::default();
        check_processors(
            &javac,
            &strings(&["P", "Q"]),
            [Some(wildcard()), Some(overriding)],
            25,
            &mut out,
        );
        assert!(
            out.findings.is_empty()
                && !out
                    .decided
                    .contains(&(DiagnosticKind::ProcessorUnmatchedOptions, None))
        );
    }

    #[test]
    fn operands_keep_binary_and_canonical_owner_prefixes() {
        let mut db = vlie_salsa::TestDb::new();
        db.add_java("package p$q; class $Owner$Type { class Member {} }");
        db.seal_workspace();
        let sources = vlie_declaration_index::workspace_type_index(db.db());
        let archive = |name: &str| name == "l$ib.$Library$Nested";
        for name in [
            "p$q.$Owner$Type",
            "p$q.$Owner$Type.Member",
            "p$q.$Owner$Type$Member",
            "l$ib.$Library$Nested",
            "l$ib.$Library$Nested.Member",
            "l$ib.$Library$Nested$Member",
        ] {
            assert!(class_exists(&sources, archive, name), "{name}");
        }
        assert!(!class_exists(&sources, archive, "p.q.$Owner$Type"));
        assert!(!class_exists(&sources, archive, "l$ib.$Library.Missing"));
    }

    #[test]
    fn a_decided_round_never_loads_another_processor() {
        let javac = JavacOptions::parse(&["-Akey".to_string()]);
        let first = Supported {
            annotation_types: Some(strings(&["module/*", "*"])),
            options: Some(strings(&["key"])),
            ..Default::default()
        };
        let processors = std::iter::once(Some(first)).chain(std::iter::once_with(|| {
            panic!("no further answer is needed")
        }));
        let mut out = Processing::default();
        check_processors(&javac, &strings(&["P", "Q"]), processors, 8, &mut out);
        assert!(out.findings.is_empty());
        assert!(
            out.decided
                .contains(&(DiagnosticKind::ProcessorUnmatchedOptions, None))
        );
    }

    #[test]
    fn supported_strings_and_unmatched_options_keep_first_occurrence_order() {
        let javac = JavacOptions::parse(&["-Az", "-Aa", "-Az", "-Aused"].map(String::from));
        let first = Supported {
            annotation_types: Some(strings(&["b*", "a*", "b*", "*"])),
            options: Some(strings(&["used"])),
            ..Default::default()
        };
        let mut out = Processing::default();
        check_processors(&javac, &strings(&["P"]), [Some(first)], 25, &mut out);
        assert_eq!(out.findings.len(), 4);
        assert!(out.findings[0].1[0].contains("'b*'"));
        assert!(out.findings[1].1[0].contains("'a*'"));
        assert_eq!(
            out.findings[2].0,
            DiagnosticKind::ProcessorRedundantTypesWithWildcard
        );
        assert!(out.findings[3].1[0].contains("[z, a]"));
    }
}

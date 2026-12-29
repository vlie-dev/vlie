// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The annotation processing diagnostics javac reports before any processor
//! runs, decided from a compilation's options, its class path's service
//! entries and the processors' class files (ADR-0591).
//!
//! javac's `JavaCompiler.initProcessAnnotations` asks whether at least one
//! processor is available, which loads the first processor `-processor`
//! names, or the first the service loader finds; `NameProcessIterator`
//! reports a class that isn't a `Processor` or that it can't instantiate
//! and stops. javac's `initProcessorLoader` loads processors, and
//! `BasicJavacTask.initPlugins` plugins, from the processor path when one is
//! given and from the class path otherwise, through a class loader whose
//! parent serves the platform's classes first; [`Loader`] reads the same
//! places. A processor module path loads through the module system, which
//! these checks don't model, so they read nothing there.
//!
//! `JavacProcessingEnvironment.ProcessorState` then checks what each
//! processor it initializes supports. For a processor that inherits
//! `AbstractProcessor`'s `getSupported*` methods, the answer is its class's
//! `@SupportedSourceVersion`, `@SupportedAnnotationTypes` and
//! `@SupportedOptions`, which the stub reader keeps; for one that overrides
//! a method, only running it tells, and the build's capture answers
//! (ADR-0592). Each answer this module gives is recorded as decided, so the
//! capture's entry for the same processor and key gives way to it.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::DiagnosticKind;
use vlie_def::ClassViewKey;
use vlie_salsa::{Db, JavacOptions};
use vlie_stubs::{
    ClassKind, ClassStub, MemberKind, Modality, ProcessorSupport, TypeRef, Visibility,
};

/// The service a processor provides.
const PROCESSOR_SERVICE: &str = "javax.annotation.processing.Processor";

/// The processor interface.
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
            for name in javac.class_names.iter().filter(|n| !n.contains('/')) {
                if class_exists(db, view, name) {
                    continue;
                }
                // `attribIdent` gives a package for a name that is no class.
                if !javac.hidden.process_packages {
                    out.push((DiagnosticKind::ProcCantFindClass, vec![name.clone()]));
                } else if !vlie_def::package_exists(db, name) {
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
fn class_exists(db: &dyn Db, view: ClassViewKey<'_>, name: &str) -> bool {
    if class_stub(db, view, name).is_some() {
        return true;
    }
    let canonical = name.replace('$', ".");
    let segments: Vec<&str> = canonical.split('.').collect();
    (0..segments.len()).any(|at| {
        let package = segments[..at].join(".");
        let binary = if package.is_empty() {
            segments[at].to_string()
        } else {
            format!("{package}.{}", segments[at])
        };
        !vlie_def::workspace_type_index(db)
            .lookup(&package, segments[at])
            .is_empty()
            || vlie_def::class_copy_named(db, view, &binary).is_some()
    })
}

/// What javac's processor discovery finds for a compilation with `javac`,
/// compiled at source level `source`, or nothing where the processors come
/// from a path the model doesn't hold. The class path is the one the
/// compilation `view` names reads, in its order (ADR-0622).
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
    let names: Vec<SmolStr> = match &javac.processors {
        Some(names) => names.clone(),
        None => loader.providers(db, PROCESSOR_SERVICE),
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
            Some(stub) => match is_processor(db, &loader, &stub, 0) {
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
    let processors: Vec<Option<Supported>> = std::iter::once(Some(supported(db, &loader, &first)))
        .chain(names[1..].iter().map(|name| {
            loader
                .class_stub(db, name)
                .filter(|stub| {
                    is_processor(db, &loader, stub, 0) == Some(true) && instantiable(stub)
                })
                .map(|stub| supported(db, &loader, &stub))
        }))
        .collect();
    // `discoverAndRunProcs` initializes processors in order while an
    // annotation of the round is unclaimed. The first round always holds
    // one, so the first processor is initialized; a later one is certain
    // only when no earlier one can match anything, because what an earlier
    // one claims depends on what its `process` returns.
    for (name, processor) in names.iter().zip(&processors) {
        let Some(processor) = processor else {
            break;
        };
        check_processor(name, processor, source, &mut out);
        let matches_nothing = processor
            .annotation_types
            .as_ref()
            .is_some_and(|types| patterns(types, source).iter().all(|p| *p == Pattern::None));
        if !matches_nothing {
            break;
        }
    }
    unmatched_options(javac, &names, &processors, source, &mut out);
    out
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
fn supported(db: &dyn Db, loader: &Loader<'_>, stub: &ClassStub) -> Supported {
    let inherited = |method: &str| inherits_from_abstract_processor(db, loader, stub, method, 0);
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
    stub: &ClassStub,
    method: &str,
    depth: usize,
) -> bool {
    if depth > 32 {
        return false;
    }
    let declares = stub.members.iter().any(|m| {
        m.name == method
            && matches!(m.kind, MemberKind::Method { .. })
            && m.signature.param_types.is_empty()
    });
    if declares {
        return false;
    }
    let Some(superclass) = stub.superclass.as_ref().and_then(type_name) else {
        return false;
    };
    if superclass == ABSTRACT_PROCESSOR {
        return true;
    }
    loader.class_stub(db, &superclass).is_some_and(|parent| {
        inherits_from_abstract_processor(db, loader, &parent, method, depth + 1)
    })
}

/// `ProcessorState`'s checks of one initialized processor: its source
/// version against the compilation's (`checkSourceVersionCompatibility`),
/// and its supported annotation types (`importStringToPattern` and the
/// wildcard check).
fn check_processor(name: &SmolStr, processor: &Supported, source: u32, out: &mut Processing) {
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
    if let Some(types) = &processor.annotation_types {
        let strings = supported_strings(types, source);
        for (string, pattern) in strings.iter().zip(patterns(types, source)) {
            if pattern == Pattern::None {
                out.findings.push((
                    DiagnosticKind::ProcessorMalformedSupportedString,
                    vec![SmolStr::from(format!(
                        "Annotation processor '{name}' lists '{string}' among its supported annotation types, which isn't a valid name or pattern, so it matches nothing. Correct the entry."
                    ))],
                ));
            }
        }
        if strings.iter().any(|s| s == "*") && strings.len() > 1 {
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
    }
}

/// `warnIfUnmatchedOptions`: the `-A` options no processor javac called
/// supports. An option no processor supports at all is unmatched, and one
/// the first processor supports while it supports `*` is matched, because
/// javac calls it in the first round; any other depends on which processors
/// javac calls, which an earlier processor's `process` decides, so then the
/// capture answers.
fn unmatched_options(
    javac: &JavacOptions,
    names: &[SmolStr],
    processors: &[Option<Supported>],
    source: u32,
    out: &mut Processing,
) {
    if javac.processor_options.is_empty() || names.len() != processors.len() {
        return;
    }
    let first_called = processors[0].as_ref().is_some_and(|p| {
        p.annotation_types
            .as_ref()
            .is_some_and(|types| supported_strings(types, source).iter().any(|s| s == "*"))
    });
    let mut unmatched: Vec<&SmolStr> = Vec::new();
    for option in &javac.processor_options {
        if unmatched.contains(&option) {
            continue;
        }
        let supports = |p: &Option<Supported>| {
            p.as_ref()
                .and_then(|p| p.options.as_ref())
                .map(|options| options.contains(option))
        };
        if first_called && supports(&processors[0]) == Some(true) {
            continue;
        }
        if processors.iter().all(|p| supports(p) == Some(false)) {
            unmatched.push(option);
            continue;
        }
        return;
    }
    if !unmatched.is_empty() {
        let list: Vec<&str> = unmatched.iter().map(|o| o.as_str()).collect();
        out.findings.push((
            DiagnosticKind::ProcessorUnmatchedOptions,
            vec![SmolStr::from(format!(
                "No annotation processor of this compilation supports the options [{}], so javac passes them to none. Drop them, or add the processor that reads them.",
                list.join(", ")
            ))],
        ));
    }
    out.decided
        .push((DiagnosticKind::ProcessorUnmatchedOptions, None));
}

/// The supported annotation type strings javac reads: as a set, in the
/// class file's order, with their module prefixes stripped at source level
/// 8 or lower, as `AbstractProcessor.getSupportedAnnotationTypes` strips
/// them.
fn supported_strings(types: &[SmolStr], source: u32) -> Vec<SmolStr> {
    let mut strings: Vec<SmolStr> = Vec::new();
    for string in types {
        let string = match string.split_once('/') {
            Some((_, rest)) if source <= 8 => SmolStr::new(rest),
            _ => string.clone(),
        };
        if !strings.contains(&string) {
            strings.push(string);
        }
    }
    strings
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

/// The patterns of `supported_strings(types, source)`, one each, as
/// `JavacProcessingEnvironment.importStringToPattern` builds them.
fn patterns(types: &[SmolStr], source: u32) -> Vec<Pattern> {
    supported_strings(types, source)
        .iter()
        .map(|s| {
            if s == "*" {
                return Pattern::All;
            }
            let package = match s.split_once('/') {
                Some((module, _)) if !vlie_salsa::is_java_name(module) => {
                    return Pattern::None;
                }
                Some((_, package)) => package,
                None => s.as_str(),
            };
            if valid_import_string(package) {
                Pattern::Some
            } else {
                Pattern::None
            }
        })
        .collect()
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
    names.split('.').all(is_identifier)
}

/// `SourceVersion.isIdentifier`: a Java identifier, keywords included.
fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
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
            Some(archives) => archives
                .iter()
                .flat_map(|entry| vlie_stubs::service_providers(db, entry.jar_id(db), service))
                .collect(),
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
        if let Some(stub) = platform_class_stub(db, self.view, binary_name) {
            return Some(stub);
        }
        archives.iter().find_map(|entry| {
            let jar = entry.jar_id(db);
            let path =
                SmolStr::new(vlie_stubs::jar_class_index(db, jar).class_path_for(binary_name)?);
            vlie_stubs::lookup_class_stub(db, jar, vlie_salsa::InternedPath::new(db, path))
                .filter(|stub| !stub.parse_failed())
        })
    }
}

/// The class file of the platform class `binary_name` the compilation
/// `view` names reads, or `None` when the copy it reads first is no JDK's.
fn platform_class_stub(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    binary_name: &str,
) -> Option<Arc<ClassStub>> {
    let classpath = db.classpath()?;
    let location = vlie_def::class_copy_named(db, view, binary_name)?;
    let entry = classpath.jars(db).get(location.jar_index as usize)?;
    if !entry.jdk_platform {
        return None;
    }
    let path = vlie_salsa::InternedPath::new(db, location.class_path);
    vlie_stubs::lookup_class_stub(db, entry.jar_id(db), path).filter(|stub| !stub.parse_failed())
}

/// The providers of `service` the `META-INF/services` entries of the
/// archives the compilation `view` names reads list, in its search order,
/// as `ServiceLoader` reads its class path.
fn class_path_providers(db: &dyn Db, view: ClassViewKey<'_>, service: &str) -> Vec<SmolStr> {
    let Some(classpath) = db.classpath() else {
        return Vec::new();
    };
    let jars = classpath.jars(db);
    vlie_def::archives_in(db, view)
        .into_iter()
        .filter_map(|index| jars.get(index as usize))
        .flat_map(|entry| vlie_stubs::service_providers(db, entry.jar_id(db), service))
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
    let mut stub = loader.class_stub(db, binary_name)?;
    for _ in 0..32 {
        if let Some(name) = &stub.constant_name {
            return Some(name.clone());
        }
        let declares = stub.members.iter().any(|m| {
            m.name == "getName"
                && matches!(m.kind, MemberKind::Method { .. })
                && m.signature.param_types.is_empty()
        });
        if declares {
            return None;
        }
        let superclass = stub.superclass.as_ref().and_then(type_name)?;
        stub = loader.class_stub(db, &superclass)?;
    }
    None
}

/// The class file of the class `binary_name` as the compilation `view`
/// names reads it: the copy its search order finds first (ADR-0571).
fn class_stub(db: &dyn Db, view: ClassViewKey<'_>, binary_name: &str) -> Option<Arc<ClassStub>> {
    let classpath = db.classpath()?;
    let location = vlie_def::class_copy_named(db, view, binary_name)?;
    let jar = classpath
        .jars(db)
        .get(location.jar_index as usize)?
        .jar_id(db);
    let path = vlie_salsa::InternedPath::new(db, location.class_path);
    vlie_stubs::lookup_class_stub(db, jar, path).filter(|stub| !stub.parse_failed())
}

/// Whether `stub` implements `javax.annotation.processing.Processor`, or
/// `None` when a supertype isn't where `loader` reads.
fn is_processor(db: &dyn Db, loader: &Loader<'_>, stub: &ClassStub, depth: usize) -> Option<bool> {
    if depth > 32 {
        return None;
    }
    let supertypes = stub.superclass.iter().chain(stub.interfaces.iter());
    for supertype in supertypes {
        let Some(name) = type_name(supertype) else {
            continue;
        };
        if name == PROCESSOR {
            return Some(true);
        }
        if name == "java.lang.Object" {
            continue;
        }
        let parent = loader.class_stub(db, &name)?;
        if is_processor(db, loader, &parent, depth + 1)? {
            return Some(true);
        }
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

    /// ADR-0622: a compilation's service providers are those of the
    /// archives it reads, in its order: `main` never reads the archive only
    /// `test` lists, and `test` reads its own first, while a read no
    /// compilation makes takes the pool.
    #[test]
    fn a_compilation_finds_the_providers_its_own_class_path_lists() {
        use std::collections::BTreeMap;
        let root = std::env::temp_dir().join(format!("vlie-providers-{}", std::process::id()));
        let archive = |name: &str, provider: &str| {
            let dir = root.join(name);
            let services = dir.join("META-INF/services");
            std::fs::create_dir_all(&services).unwrap();
            std::fs::write(services.join(PROCESSOR_SERVICE), format!("{provider}\n")).unwrap();
            let mut hash = [0u8; 16];
            hash[..name.len()].copy_from_slice(name.as_bytes());
            hash[15] = std::process::id() as u8;
            vlie_salsa::JarEntry::new(dir, hash)
        };
        let (shared, tests_only) = (archive("shared", "a.Shared"), archive("tests", "b.Test"));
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
            (id("test"), compilation(vec![tests_path, shared_path])),
        ]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);
        let db = db.db();
        let providers = |view: ClassViewKey<'_>| class_path_providers(db, view, PROCESSOR_SERVICE);
        assert_eq!(
            providers(ClassViewKey::of_compilation(db, id("main"))),
            strings(&["a.Shared"])
        );
        assert_eq!(
            providers(ClassViewKey::of_compilation(db, id("test"))),
            strings(&["b.Test", "a.Shared"])
        );
        assert_eq!(
            providers(ClassViewKey::POOL),
            strings(&["a.Shared", "b.Test"])
        );
        std::fs::remove_dir_all(&root).ok();
    }

    fn strings(values: &[&str]) -> Vec<SmolStr> {
        values.iter().copied().map(SmolStr::new).collect()
    }

    #[test]
    fn a_supported_string_is_a_pattern_as_javac_reads_it() {
        let read = |values: &[&str], source| patterns(&strings(values), source);
        assert_eq!(
            read(&["*", "a.B", "a.*", "m/a.B"], 25),
            [Pattern::All, Pattern::Some, Pattern::Some, Pattern::Some]
        );
        assert_eq!(
            read(&["java.lang.*,javx.lang.*", "a*", "a.*.b", "class/a.B"], 25),
            [Pattern::None; 4]
        );
        // Below 9 the module prefix is stripped before the check.
        assert_eq!(read(&["class/a.B"], 8), [Pattern::Some]);
        assert_eq!(supported_strings(&strings(&["m/*", "*"]), 8), ["*"]);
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
        unmatched_options(&javac, &strings(&["P"]), &[Some(wildcard())], 25, &mut out);
        assert_eq!(out.findings.len(), 1);
        assert!(out.findings[0].1[0].contains("[unknownOption]"));

        let reads = JavacOptions::parse(&["-AsupportedOption".to_string()]);
        let mut out = Processing::default();
        unmatched_options(&reads, &strings(&["P"]), &[Some(wildcard())], 25, &mut out);
        assert!(out.findings.is_empty());
        assert_eq!(out.decided.len(), 1);

        // A processor that overrides `getSupportedOptions` may read it.
        let overriding = Supported {
            options: None,
            ..wildcard()
        };
        let mut out = Processing::default();
        unmatched_options(
            &javac,
            &strings(&["P", "Q"]),
            &[Some(wildcard()), Some(overriding)],
            25,
            &mut out,
        );
        assert!(out.findings.is_empty() && out.decided.is_empty());
    }
}

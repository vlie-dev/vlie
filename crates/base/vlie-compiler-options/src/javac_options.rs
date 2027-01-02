// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The javac options the analysis reads from a build module's javac
//! arguments (ADR-0535).
//!
//! The project model records each module's javac arguments as the build
//! passes them, so this is the one reading of javac's argument grammar: an
//! option two checks read is read the same way by both.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use smol_str::SmolStr;

mod hidden;
mod lint;
mod module_source_path;

pub use hidden::HiddenOptions;
pub use lint::{DoclintOptions, LintOptions};
use module_source_path::module_source_path_error;

/// One `--add-exports module/package=target(,target)*` entry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AddExports {
    /// The module that exports the package.
    pub module: SmolStr,
    /// The exported package, dot-separated.
    pub package: SmolStr,
    /// The modules it is exported to; `ALL-UNNAMED` names the unnamed module.
    pub targets: Vec<SmolStr>,
}

/// One javac plugin invocation, contained in one compiler argument.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavacPlugin {
    /// Plugin name as accepted by javac.
    pub name: SmolStr,
    /// Space-separated operands in order.
    pub args: Vec<SmolStr>,
}

/// The javac options of one compilation that change what the analysis
/// reports.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct JavacOptions {
    /// Plugins requested with `-Xplugin:`.
    pub plugins: Vec<JavacPlugin>,
    /// The archives and directories of `--module-path` (`-p`), in order.
    pub module_path: Vec<PathBuf>,
    /// Every module `--add-modules` names, each occurrence's list joined,
    /// `ALL-MODULE-PATH` and `ALL-SYSTEM` kept as written.
    pub add_modules: Vec<SmolStr>,
    /// The modules of the last `--limit-modules`, which replaces any earlier
    /// one.
    pub limit_modules: Option<Vec<SmolStr>>,
    /// Each `--add-reads module=target(,target)*`, as the module and its
    /// targets.
    pub add_reads: Vec<(SmolStr, Vec<SmolStr>)>,
    /// Each `--add-exports` entry.
    pub add_exports: Vec<AddExports>,
    /// Whether `--enable-preview` is given.
    pub enable_preview: bool,
    /// The value of the last `-d`, including an empty path for the
    /// working directory. `None` when `-d` is not passed.
    pub output_dir: Option<PathBuf>,
    /// The encoding of the last `-encoding`, as written; `None` reads source
    /// files as UTF-8, the platform default javac 25 takes (ADR-0545).
    pub encoding: Option<SmolStr>,
    /// Whether `-Werror` is given.
    pub werror: bool,
    /// Whether `-nowarn` is given, which makes javac's `Log` drop every
    /// warning that isn't mandatory (ADR-0675).
    pub nowarn: bool,
    /// The entries of the last `-Xbootclasspath:`, `-bootclasspath` or
    /// `--boot-class-path`, which replaces the platform's classes; an empty
    /// list names no entry at all.
    pub boot_class_path: Option<Vec<PathBuf>>,
    /// The entries of the last `-classpath`, `-cp` or `--class-path`, as
    /// written; javac's `Locations` reports each one it doesn't find
    /// (REQ-6960).
    pub class_path: Option<Vec<PathBuf>>,
    /// Each `--patch-module module=path(:path)*`, as the module and the
    /// directories whose files javac compiles into it (ADR-0547).
    pub patch_modules: Vec<(SmolStr, Vec<PathBuf>)>,
    /// The value of the last `--module-source-path`, kept as written; its
    /// presence puts javac in its multi-module mode (ADR-0547).
    pub module_source_path: Option<String>,
    /// The entries of the last `-sourcepath` or `--source-path`, the
    /// directories javac reads a class's source from on demand (ADR-0570);
    /// `None` when the option isn't given, and an empty list when it is given
    /// an empty value, which javac still counts as a source path.
    pub source_path: Option<Vec<PathBuf>>,
    /// The value of the last `--system`, the JDK whose modules the
    /// compilation reads, or `none`; `None` reads the running JDK's.
    pub system: Option<SmolStr>,
    /// The compact profile `-profile` limits the compilation to, `None`
    /// without the option or with a name javac doesn't know (ADR-0549).
    pub profile: Option<Profile>,
    /// The hidden `-XD` options that change what javac reports (ADR-0550).
    pub hidden: HiddenOptions,
    /// The lint categories `-Xlint` and `-Xlint:` switch (ADR-0670).
    pub lint: LintOptions,
    /// The doclint groups `-Xdoclint` and `-Xdoclint:` switch (ADR-0675).
    pub doclint: DoclintOptions,
    /// The form of the last `-Xdiags:`, `None` without one (ADR-0586).
    pub diags: Option<DiagsForm>,
    /// Why javac's file manager rejects the value of an option, by the
    /// option's name, such as a module source path with a misplaced `*`; the
    /// rejected value takes no effect (ADR-0590).
    pub rejected: Vec<(SmolStr, String)>,
    /// Whether `--add-opens` is given.
    pub add_opens: bool,
    /// The modules of the last `-m` or `--module`, the modules a module
    /// source path compilation compiles whole.
    pub modules_to_compile: Option<Vec<SmolStr>>,
    /// The value of the last `-source` or `--source`, as written.
    pub source: Option<SmolStr>,
    /// The value of the last `-target` or `--target`, as written.
    pub target: Option<SmolStr>,
    /// The entries of the last `-processorpath` or `--processor-path`, where
    /// javac loads processors and plugins from in place of the class path
    /// (`JavacProcessingEnvironment.initProcessorLoader`); `None` when the
    /// option isn't given, and an empty list when it is given an empty
    /// value, which javac still counts as a processor path.
    pub processor_path: Option<Vec<PathBuf>>,
    /// Whether `--processor-module-path` is given.
    pub processor_module_path: bool,
    /// The processors the last `-processor` names, by binary name.
    pub processors: Option<Vec<SmolStr>>,
    /// The value of the last `-proc:`, `none`, `only` or `full`.
    pub proc: Option<SmolStr>,
    /// The keys of the `-Akey[=value]` options, in order.
    pub processor_options: Vec<SmolStr>,
    /// Whether `-Xprint` is given, which runs javac's printing processor.
    pub xprint: bool,
    /// The class names given as operands, which javac's `SOURCEFILE` option
    /// takes for a word that isn't a `.java` file and is a name
    /// (`SourceVersion.isName`), optionally after a module name and `/`: the
    /// classes annotation processing reads besides the sources.
    pub class_names: Vec<SmolStr>,
    /// The elements of the path options javac's file manager reads that
    /// don't exist, each option's in order and each once
    /// ([`JavacOptions::find_missing_path_elements_with`]). Whoever
    /// reads the build fills it outside the database, so the check
    /// that reports them reads no file system.
    pub missing_path_elements: Vec<PathBuf>,
}

impl JavacOptions {
    /// Whether the options ask for annotation processing explicitly, as
    /// javac's `JavaCompiler.explicitAnnotationProcessingRequested` reads
    /// them: a processor, a processor path or module path, `-proc:only`,
    /// `-proc:full`, an `-A` option or `-Xprint`.
    pub fn requests_processing(&self) -> bool {
        self.processors.is_some()
            || self.processor_path.is_some()
            || self.processor_module_path
            || matches!(self.proc.as_deref(), Some("only" | "full"))
            || !self.processor_options.is_empty()
            || self.xprint
    }

    /// Records in `missing_path_elements` each element of a path option
    /// that doesn't exist on `probe`, a relative one read against `base`, the
    /// directory javac runs in. javac's `Locations` reads `--module-path`,
    /// each `--patch-module`, `-classpath`, `-processorpath`, `-sourcepath`
    /// and the boot class path whatever else the compilation does,
    /// `-proc:none` included, and reports a missing element of one option
    /// once.
    pub fn find_missing_path_elements_with(&mut self, base: &Path, probe: &dyn crate::PathProbe) {
        let options = [Some(&self.module_path)]
            .into_iter()
            .chain(self.patch_modules.iter().map(|(_, paths)| Some(paths)))
            .chain([
                self.class_path.as_ref(),
                self.processor_path.as_ref(),
                self.source_path.as_ref(),
                self.boot_class_path.as_ref(),
            ])
            .flatten();
        let mut missing = Vec::new();
        for elements in options {
            let mut seen = FxHashSet::default();
            for element in elements {
                if element.as_os_str().is_empty() || !seen.insert(element.as_path()) {
                    continue;
                }
                if !probe.exists(&base.join(element)) {
                    missing.push(element.clone());
                }
            }
        }
        self.missing_path_elements = missing;
    }

    /// Resolves relative path entries against `base`, the directory javac
    /// runs in, as javac's file manager and processor class loader read
    /// them: `--processor-path` (`-processorpath`), `--module-path` (`-p`),
    /// and each `--patch-module` entry.
    ///
    /// Call [`JavacOptions::find_missing_path_elements_with`] before
    /// this method when `missing_path_elements` should preserve the
    /// raw spellings from the compiler arguments.
    pub fn resolve_paths(&mut self, base: &Path) {
        if let Some(entries) = self.processor_path.as_mut() {
            for entry in entries.iter_mut() {
                *entry = vlie_core::join_path(base, entry);
            }
        }
        for entry in &mut self.module_path {
            *entry = vlie_core::join_path(base, entry);
        }
        for (_, paths) in &mut self.patch_modules {
            for entry in paths.iter_mut() {
                *entry = vlie_core::join_path(base, entry);
            }
        }
    }
}

/// Whether `word` is an operand javac's `SOURCEFILE` option reads as a class
/// name: no `.java` file, and a name, or a module name and a name joined by
/// `/`.
fn is_class_name_operand(word: &str) -> bool {
    if word.ends_with(".java") {
        return false;
    }
    match word.split_once('/') {
        Some((module, name)) => is_java_name(module) && is_java_name(name),
        None => is_java_name(word),
    }
}

/// Whether `name` is a qualified name javac's `SourceVersion.isName`
/// accepts: dot-separated identifiers, none of them a keyword at javac 25's
/// level or the literals `true`, `false` and `null`.
pub fn is_java_name(name: &str) -> bool {
    const RESERVED: &[&str] = &[
        "abstract",
        "assert",
        "boolean",
        "break",
        "byte",
        "case",
        "catch",
        "char",
        "class",
        "const",
        "continue",
        "default",
        "do",
        "double",
        "else",
        "enum",
        "extends",
        "final",
        "finally",
        "float",
        "for",
        "goto",
        "if",
        "implements",
        "import",
        "instanceof",
        "int",
        "interface",
        "long",
        "native",
        "new",
        "package",
        "private",
        "protected",
        "public",
        "return",
        "short",
        "static",
        "strictfp",
        "super",
        "switch",
        "synchronized",
        "this",
        "throw",
        "throws",
        "transient",
        "try",
        "void",
        "volatile",
        "while",
        "_",
        "true",
        "false",
        "null",
    ];
    name.split('.')
        .all(|part| vlie_core::is_java_identifier(part) && !RESERVED.contains(&part))
}

/// The form `-Xdiags:` asks javac to give its method resolution errors in.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiagsForm {
    /// `-Xdiags:compact`.
    Compact,
    /// `-Xdiags:verbose`.
    Verbose,
}

/// A compact profile of Java SE 8, as `-profile` names it
/// (`com.sun.tools.javac.jvm.Profile`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Profile {
    /// `compact1`, the smallest profile.
    Compact1,
    /// `compact2`, which adds to `compact1`.
    Compact2,
    /// `compact3`, which adds to `compact2`.
    Compact3,
}

impl Profile {
    /// The profile `-profile` names `name`, or `None` for a name javac
    /// doesn't know.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "compact1" => Some(Profile::Compact1),
            "compact2" => Some(Profile::Compact2),
            "compact3" => Some(Profile::Compact3),
            _ => None,
        }
    }

    /// The name `-profile` takes, `compact1`.
    pub fn name(self) -> &'static str {
        match self {
            Profile::Compact1 => "compact1",
            Profile::Compact2 => "compact2",
            Profile::Compact3 => "compact3",
        }
    }

    /// The profile's number, which `ct.sym`'s `jdk.Profile+Annotation`
    /// compares with: a class whose number is higher is outside the profile.
    pub fn value(self) -> u8 {
        match self {
            Profile::Compact1 => 1,
            Profile::Compact2 => 2,
            Profile::Compact3 => 3,
        }
    }
}

impl JavacOptions {
    /// Reads `args` as javac reads its command line: a long option takes its
    /// value as the next word or after `=`, `-profile` as the next word,
    /// `--add-modules`, `--add-reads`, `--add-exports` and `--patch-module`
    /// accumulate over their occurrences, and `--limit-modules`,
    /// `--module-path`, `--module-source-path` and `-profile` keep their last
    /// (`com.sun.tools.javac.main.Option`). An option this type doesn't read,
    /// with its value, is skipped.
    pub fn parse(args: &[String]) -> Self {
        let mut options = JavacOptions::default();
        let mut words = args.iter();
        while let Some(word) = words.next() {
            if let Some(spec) = word.strip_prefix("-Xplugin:") {
                let mut parts = spec.split_whitespace();
                if let Some(name) = parts.next() {
                    options.plugins.push(JavacPlugin {
                        name: name.into(),
                        args: parts.map(SmolStr::new).collect(),
                    });
                }
                continue;
            }
            let (name, inline) = match word.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
                _ => (word.as_str(), None),
            };
            let takes_value = vlie_core::javac_option_takes_value(name);
            match word.as_str() {
                "--enable-preview" => {
                    options.enable_preview = true;
                    continue;
                }
                "-Werror" => {
                    options.werror = true;
                    continue;
                }
                "-nowarn" => {
                    options.nowarn = true;
                    continue;
                }
                "-Xprint" => {
                    options.xprint = true;
                    continue;
                }
                "-deprecation" => {
                    options.lint.enabled.push(SmolStr::new("deprecation"));
                    continue;
                }
                "-warnunchecked" => {
                    options.lint.enabled.push(SmolStr::new("unchecked"));
                    continue;
                }
                _ => {}
            }
            if !word.starts_with('-') && !word.starts_with('@') {
                if is_class_name_operand(word) {
                    options.class_names.push(SmolStr::new(word));
                }
                continue;
            }
            if let Some(value) = name.strip_prefix("-proc:") {
                options.proc = Some(SmolStr::new(value));
                continue;
            }
            // `-Akey[=value]`: javac keys an option by what precedes `=`, and
            // takes only dot-separated identifiers, keywords included
            // (`Option.A`).
            if let Some(option) = name.strip_prefix("-A") {
                let key = option.split_once('=').map_or(option, |(key, _)| key);
                if key.split('.').all(vlie_core::is_java_identifier) {
                    options.processor_options.push(SmolStr::new(key));
                }
                continue;
            }
            // `-Xbootclasspath:` takes its value in the same word; the `/a:`
            // and `/p:` forms append and prepend, and leave the platform's
            // classes in place.
            if let Some(value) = name.strip_prefix("-Xbootclasspath:") {
                options.boot_class_path = Some(path_list(value));
                continue;
            }
            // `-Xdiags:` takes one of its two forms, and a later one
            // replaces an earlier one (`Option.process` for a `ONEOF`
            // choice); javac rejects any other value.
            if let Some(value) = name.strip_prefix("-Xdiags:") {
                match value {
                    "compact" => options.diags = Some(DiagsForm::Compact),
                    "verbose" => options.diags = Some(DiagsForm::Verbose),
                    _ => {}
                }
                continue;
            }
            if word == "-Xlint" {
                options.lint.all = true;
                continue;
            }
            if let Some(value) = word.strip_prefix("-Xlint:") {
                options.lint.read(value);
                continue;
            }
            if word == "-Xdoclint" {
                options.doclint.bare = true;
                continue;
            }
            if let Some(value) = word.strip_prefix("-Xdoclint:") {
                options.doclint.custom.push(SmolStr::new(value));
                continue;
            }
            if let Some(value) = word.strip_prefix("-Xdoclint/package:") {
                options.doclint.packages.push(SmolStr::new(value));
                continue;
            }
            // A hidden option carries its value after `=` in its own word.
            if let Some(hidden) = word.strip_prefix("-XD") {
                options.hidden.read(hidden);
                continue;
            }
            if !takes_value {
                continue;
            }
            let Some(value) = inline.or_else(|| words.next().cloned()) else {
                break;
            };
            match name {
                "--module-path" | "-p" => {
                    options.module_path = path_list(&value);
                }
                "-d" => options.output_dir = Some(PathBuf::from(&value)),
                "-encoding" => options.encoding = Some(SmolStr::new(&value)),
                "--system" => options.system = Some(SmolStr::new(&value)),
                "-bootclasspath" | "--boot-class-path" => {
                    options.boot_class_path = Some(path_list(&value));
                }
                "-sourcepath" | "--source-path" => {
                    options.source_path = Some(path_list(&value));
                }
                "-classpath" | "-cp" | "--class-path" => {
                    options.class_path = Some(path_list(&value));
                }
                "--add-modules" => options.add_modules.extend(names(&value)),
                "--limit-modules" => options.limit_modules = Some(names(&value).collect()),
                "--add-reads" => {
                    if let Some((module, targets)) = value.split_once('=') {
                        options
                            .add_reads
                            .push((SmolStr::new(module), names(targets).collect()));
                    }
                }
                "--add-exports" => {
                    if let Some((source, targets)) = value.split_once('=')
                        && let Some((module, package)) = source.split_once('/')
                    {
                        options.add_exports.push(AddExports {
                            module: SmolStr::new(module),
                            package: SmolStr::new(package),
                            targets: names(targets).collect(),
                        });
                    }
                }
                "--patch-module" => {
                    if let Some((module, paths)) = value.split_once('=')
                        && !module.is_empty()
                    {
                        options.patch_modules.push((
                            SmolStr::new(module),
                            std::env::split_paths(paths)
                                .filter(|p| !p.as_os_str().is_empty())
                                .collect(),
                        ));
                    }
                }
                "--module-source-path" => match module_source_path_error(&value) {
                    // javac's `Locations` throws, `BaseFileManager` reports
                    // `illegal.argument.for.option`, and the location stays
                    // unset, whatever a later occurrence names.
                    Some(reason) => {
                        options.module_source_path = None;
                        options
                            .rejected
                            .push((SmolStr::new("--module-source-path"), reason));
                    }
                    None if options.rejected.is_empty() => {
                        options.module_source_path = Some(value);
                    }
                    None => {}
                },
                "-profile" => options.profile = Profile::from_name(&value),
                "--add-opens" => options.add_opens = true,
                "-m" | "--module" => options.modules_to_compile = Some(names(&value).collect()),
                "-source" | "--source" => options.source = Some(SmolStr::new(&value)),
                "-target" | "--target" => options.target = Some(SmolStr::new(&value)),
                "-processorpath" | "--processor-path" => {
                    options.processor_path = Some(path_list(&value));
                }
                "--processor-module-path" => options.processor_module_path = true,
                "-processor" => options.processors = Some(names(&value).collect()),
                _ => {}
            }
        }
        options
    }

    /// Whether javac gives method resolution errors in their compact form,
    /// as `Resolve`'s constructor sets `compactMethodDiags`: under
    /// `-Xdiags:compact`, or with no `-Xdiags:` and no `-XDrawDiagnostics`.
    /// The compact form reports an argument a lone candidate rejects at the
    /// argument, where the verbose form reports the candidate at the call
    /// (ADR-0586).
    pub fn compact_method_diags(&self) -> bool {
        match self.diags {
            Some(DiagsForm::Compact) => true,
            Some(DiagsForm::Verbose) => false,
            None => !self.hidden.raw_diagnostics,
        }
    }

    /// Whether `--add-exports` exports `package` of `module` to `target`.
    pub fn exports_to(&self, module: &str, package: &str, target: &str) -> bool {
        self.add_exports.iter().any(|e| {
            e.module == module && e.package == package && e.targets.iter().any(|t| t == target)
        })
    }

    /// Whether `--add-exports` exports `package` of `module` to the unnamed
    /// module.
    pub fn exports_to_unnamed(&self, module: &str, package: &str) -> bool {
        self.exports_to(module, package, "ALL-UNNAMED")
    }

    /// The module `--patch-module` compiles `file` into: the one with a
    /// directory `file` lies under, as javac's
    /// `getLocationForModule(PATCH_MODULE_PATH, file)` finds it. A relative
    /// directory is read against `base`, the directory javac runs in, using
    /// `probe` for symlink canonicalization.
    pub fn patched_module_with(
        &self,
        file: &Path,
        base: &Path,
        probe: &dyn crate::PathProbe,
    ) -> Option<&SmolStr> {
        self.patch_modules.iter().find_map(|(module, dirs)| {
            dirs.iter()
                .any(|dir| {
                    let joined = base.join(dir);
                    file.starts_with(&joined)
                        || probe
                            .canonicalize(&joined)
                            .is_ok_and(|canonical| file.starts_with(canonical))
                })
                .then_some(module)
        })
    }
}

/// The non-empty entries of a path list, as javac splits one.
fn path_list(value: &str) -> Vec<PathBuf> {
    std::env::split_paths(value)
        .filter(|p| !p.as_os_str().is_empty())
        .collect()
}

/// The non-empty names of a comma-separated list.
fn names(list: &str) -> impl Iterator<Item = SmolStr> + '_ {
    list.split(',').filter(|n| !n.is_empty()).map(SmolStr::new)
}

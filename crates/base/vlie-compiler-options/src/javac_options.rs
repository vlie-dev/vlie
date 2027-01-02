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
    /// Select compilation-specific options from the build's captured facts.
    /// A compilation's arguments replace the module's arguments when given.
    /// Maven infers a module path from JARs and declared modules; Gradle
    /// infers it only from declared modules. Inference applies to named
    /// compilations with no recorded module path. `declares_module` probes
    /// an archive or class directory for explicit module metadata.
    /// Returns `None` when the module's options already suffice.
    pub fn for_build_compilation(
        &self,
        own: Option<Self>,
        build_system: Option<&str>,
        modular: bool,
        class_path: &[PathBuf],
        mut declares_module: impl FnMut(&Path) -> bool,
    ) -> Option<Self> {
        let effective = own.as_ref().unwrap_or(self);
        if !modular
            || !effective.module_path.is_empty()
            || !matches!(build_system, Some("maven" | "gradle"))
        {
            return own;
        }
        let inferred: Vec<_> = class_path
            .iter()
            .filter(|entry| {
                (build_system == Some("maven") && entry.extension().is_some_and(|ext| ext == "jar"))
                    || declares_module(entry)
            })
            .cloned()
            .collect();
        if inferred.is_empty() {
            return own;
        }
        let mut effective = own.unwrap_or_else(|| self.clone());
        effective.module_path = inferred;
        Some(effective)
    }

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

/// The lint categories a compilation's `-Xlint` options switch, which
/// javac's `Options` records and its root `Lint` reads (ADR-0670). The
/// options accumulate in any order: javac stores each `-Xlint:` value as a
/// set entry, so `-Xlint:all -Xlint:-serial` and `-Xlint:-serial,all` are one
/// setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LintOptions {
    /// Whether `-Xlint` or `-Xlint:all` is given.
    pub all: bool,
    /// Whether `-Xlint:none` is given.
    pub none: bool,
    /// The categories `-Xlint:<category>` names, by their canonical name.
    pub enabled: Vec<SmolStr>,
    /// The categories `-Xlint:-<category>` names, by their canonical name.
    pub disabled: Vec<SmolStr>,
}

/// javac's aliases of a lint category's option name, with the category's
/// own name (`LintCategory`'s `optionList`).
const LINT_ALIASES: &[(&str, &str)] = &[("synchronization", "identity")];

impl LintOptions {
    /// Reads the value of one `-Xlint:` option, a comma-separated list.
    fn read(&mut self, value: &str) {
        for item in value.split(',').filter(|i| !i.is_empty()) {
            let canonical = |name: &str| {
                SmolStr::new(
                    LINT_ALIASES
                        .iter()
                        .find(|(alias, _)| *alias == name)
                        .map_or(name, |(_, category)| category),
                )
            };
            match item {
                "all" => self.all = true,
                "none" => self.none = true,
                _ => match item.strip_prefix('-') {
                    Some(name) => self.disabled.push(canonical(name)),
                    None => self.enabled.push(canonical(item)),
                },
            }
        }
    }

    /// Whether javac enables the lint `category` under these options, in a
    /// compilation at `release` that enables preview features or not
    /// (`preview`). javac's root `Lint` starts from every category under
    /// `-Xlint` or `-Xlint:all`, from none under `-Xlint:none` and from its
    /// defaults otherwise (`vlie_diagnostics::javac_default_lint`), then adds each
    /// category an `-Xlint:<category>` names and removes each one only an
    /// `-Xlint:-<category>` names (`Lint.initializeRootIfNeeded`). The
    /// `options` warnings are reported outside `Lint`, by `Arguments` and
    /// `Modules`, unless `Options.isLintDisabled` says the category is off:
    /// under `-Xlint:none` or `-Xlint:-options`. The `path` warnings come
    /// from the file manager's `Locations`, which reports them only where
    /// `Options.isLintSet("path")` holds: `-Xlint:path`, or `-Xlint` or
    /// `-Xlint:all` without `-Xlint:-path`.
    pub fn enables(&self, category: &str, release: vlie_core::JavaVersion, preview: bool) -> bool {
        let named = |list: &[SmolStr]| list.iter().any(|c| c == category);
        if category == "options" {
            return !self.none && !named(&self.disabled);
        }
        if category == "path" {
            return named(&self.enabled) || (self.all && !named(&self.disabled));
        }
        if named(&self.enabled) {
            return true;
        }
        if named(&self.disabled) {
            return false;
        }
        if self.all {
            return true;
        }
        !self.none && vlie_diagnostics::javac_default_lint(category, release, preview)
    }
}

/// The `-Xdoclint` options of one compilation, which javac hands its doclint
/// as `-Xmsgs` and `-Xmsgs:<value>` (`Arguments.getDocLintOpts`), in order
/// (ADR-0675).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DoclintOptions {
    /// Whether `-Xdoclint` is given, which enables every group for every
    /// access level.
    pub bare: bool,
    /// The value of each `-Xdoclint:` option, a comma-separated list of
    /// `[-]group[/access]` entries, `all` and `none` among the groups.
    pub custom: Vec<SmolStr>,
}

/// doclint's access levels, from the most to the least restricted
/// (`jdk.javadoc.internal.tool.AccessLevel`).
const DOCLINT_ACCESS: [&str; 4] = ["private", "package", "protected", "public"];

impl DoclintOptions {
    /// Whether doclint checks the comments of declarations at every access
    /// level for messages of `group`, `syntax` or `missing`: javac runs
    /// doclint only when an option enables it and the options aren't
    /// `-Xdoclint:none` alone (`Arguments.getDocLintOpts`), and then
    /// `Messages.Options.isEnabled` decides each group and access level from
    /// the entries in order, a later entry for a name replacing an earlier
    /// one. A group enabled only for some access levels counts as off,
    /// because the checks don't tell a declaration's access apart.
    pub fn enables_everywhere(&self, group: &str) -> bool {
        if !self.bare && self.custom.iter().all(|v| v.trim() == "none") {
            return false;
        }
        // `Messages.Options.map`: an entry's name to its access level's
        // index in `DOCLINT_ACCESS`.
        let mut map: Vec<(String, usize)> = Vec::new();
        fn put(map: &mut Vec<(String, usize)>, name: &str, access: usize) {
            map.retain(|(n, _)| n != name);
            map.push((name.to_string(), access));
        }
        if self.bare {
            put(&mut map, "all", 0);
        }
        for entry in self.custom.iter().flat_map(|v| v.split(',')) {
            let entry = entry.trim().to_lowercase();
            if entry.is_empty() || entry == "stats" {
                continue;
            }
            let (name, access) = match entry.split_once('/') {
                Some((name, access)) => {
                    let Some(level) = DOCLINT_ACCESS.iter().position(|a| *a == access) else {
                        return false;
                    };
                    (name.to_string(), level)
                }
                // A bare negated entry is `PUBLIC`, any other `PRIVATE`.
                None if entry.starts_with('-') => (entry.clone(), 3),
                None => (entry.clone(), 0),
            };
            put(&mut map, &name, access);
        }
        if map.is_empty() {
            put(&mut map, "all", 2);
        }
        let get = |name: &str| map.iter().find(|(n, _)| n == name).map(|(_, a)| *a);
        let enabled_at = |access: usize| {
            if get(group).is_some_and(|al| access >= al) {
                return true;
            }
            match get("all") {
                Some(al) if access >= al => {
                    get(&format!("-{group}")).is_none_or(|not| access > not)
                }
                _ => false,
            }
        };
        (0..DOCLINT_ACCESS.len()).all(enabled_at)
    }
}

/// The hidden `-XDname` and `-XDname=value` options javac reads that change
/// what it reports, each read where javac reads it (ADR-0550).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct HiddenOptions {
    /// `-XDforcePreview`: `Preview.isPreview` makes every feature it lists a
    /// preview feature, such as `var` in an implicit lambda.
    pub force_preview: bool,
    /// `-XDfind=mode(,mode)*`: the `Analyzer` modes, `diamond`, `lambda`,
    /// `method` and `local`, with `all` for every one and `-mode` taking one
    /// away.
    pub find: Vec<SmolStr>,
    /// `-XDuseBeforeDeclarationWarning`: `Attr.checkInit` warns on a field a
    /// static or instance initializer reads by its qualified name before it is
    /// declared.
    pub use_before_declaration_warning: bool,
    /// `-XDwarnOnAccessToMembers`: `Check.checkAccessFromSerializableElement`
    /// warns on any member a serializable lambda or class reads.
    pub warn_on_access_to_members: bool,
    /// `-XDprocess.packages`: annotation processing takes package names among
    /// its class names.
    pub process_packages: bool,
    /// `-XDrawDiagnostics`: besides printing each diagnostic by its key,
    /// it turns `Resolve`'s compact method diagnostics off unless
    /// `-Xdiags:compact` turns them back on (ADR-0586).
    pub raw_diagnostics: bool,
}

impl HiddenOptions {
    /// Whether the `Analyzer` mode `mode` is on, as
    /// `Analyzer.AnalyzerMode.getAnalyzerModes` reads `-XDfind`.
    pub fn finds(&self, mode: &str) -> bool {
        let named = |m: &str| self.find.iter().any(|f| f == m);
        (named("all") || named(mode)) && !named(&format!("-{mode}"))
    }

    /// Whether these options turn on a diagnostic whose javac lint category
    /// is the hidden option `lint`, written as javac takes it, such as
    /// `-XDfind=diamond` or `-XDuseBeforeDeclarationWarning`.
    pub fn enables(&self, lint: &str) -> bool {
        match lint.strip_prefix("-XD") {
            Some("useBeforeDeclarationWarning") => self.use_before_declaration_warning,
            Some("warnOnAccessToMembers") => self.warn_on_access_to_members,
            Some(other) => other
                .strip_prefix("find=")
                .is_some_and(|mode| self.finds(mode)),
            None => false,
        }
    }

    /// Reads one `-XD` word's name and value, ignoring a name javac doesn't
    /// read for a diagnostic.
    fn read(&mut self, word: &str) {
        let (name, value) = word.split_once('=').unwrap_or((word, ""));
        match name {
            "forcePreview" => self.force_preview = true,
            "find" => self
                .find
                .extend(value.split(',').filter(|m| !m.is_empty()).map(SmolStr::new)),
            "useBeforeDeclarationWarning" => self.use_before_declaration_warning = true,
            "warnOnAccessToMembers" => self.warn_on_access_to_members = true,
            "process.packages" => self.process_packages = true,
            "rawDiagnostics" => self.raw_diagnostics = true,
            _ => {}
        }
    }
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
            match name {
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
            // `-Akey[=value]`: javac keys an option by what precedes `=`.
            if let Some(option) = name.strip_prefix("-A")
                && !option.is_empty()
            {
                let key = option.split_once('=').map_or(option, |(key, _)| key);
                options.processor_options.push(SmolStr::new(key));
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
                    // unset.
                    Some(reason) => {
                        options.module_source_path = None;
                        options
                            .rejected
                            .push((SmolStr::new("--module-source-path"), reason));
                    }
                    None => options.module_source_path = Some(value),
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

/// Why javac rejects `value` as a `--module-source-path`, in its own words,
/// or `None` when it accepts it: `Locations.ModuleSourcePathLocationHandler`
/// expands `{a,b}` alternatives, failing on unbalanced braces, and accepts a
/// `*` only as a whole segment, once, after a separator. A module-specific
/// form, `module=path`, is read as paths and never fails here.
///
/// Validates brace balance and `*` placement across all brace expansions in
/// linear time without materializing the Cartesian product, so valid large
/// paths never produce a false rejection and adversarial nesting never
/// overflows the stack or exhausts memory (`REQ-6913`, `REQ-9889`).
fn module_source_path_error(value: &str) -> Option<String> {
    let module_specific = |v: &str| {
        v.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '$' | '_' | '.'))
        })
    };
    if module_specific(value) {
        return None;
    }
    let separator = if cfg!(windows) { ';' } else { ':' };
    for part in value.split(separator) {
        if let Err(reason) = validate_brace_pattern(part) {
            return Some(reason);
        }
    }
    None
}

fn is_path_separator(c: char) -> bool {
    c == '/' || c == std::path::MAIN_SEPARATOR
}

/// AST node for a brace-expansion pattern, stored in a flat arena so parsing
/// and validation are iterative (`O(N)` time and memory, no call recursion).
enum BraceNode<'a> {
    Literal(&'a str),
    Concat(Vec<usize>),
    Alt(Vec<usize>),
}

/// Summary of the boundary characters and `*` occurrence across all strings
/// generated by an internally-valid [`BraceNode`].
#[derive(Copy, Clone, Default)]
struct PatternSummary {
    can_be_empty: bool,
    starts_with_sep: bool,
    starts_with_other: bool,
    starts_with_star: bool,
    ends_with_sep: bool,
    ends_with_other: bool,
    ends_with_star: bool,
    has_star: bool,
}

impl PatternSummary {
    fn union(self, other: Self) -> Self {
        Self {
            can_be_empty: self.can_be_empty || other.can_be_empty,
            starts_with_sep: self.starts_with_sep || other.starts_with_sep,
            starts_with_other: self.starts_with_other || other.starts_with_other,
            starts_with_star: self.starts_with_star || other.starts_with_star,
            ends_with_sep: self.ends_with_sep || other.ends_with_sep,
            ends_with_other: self.ends_with_other || other.ends_with_other,
            ends_with_star: self.ends_with_star || other.ends_with_star,
            has_star: self.has_star || other.has_star,
        }
    }

    fn concat(self, right: Self) -> Self {
        Self {
            can_be_empty: self.can_be_empty && right.can_be_empty,
            starts_with_sep: self.starts_with_sep || (self.can_be_empty && right.starts_with_sep),
            starts_with_other: self.starts_with_other
                || (self.can_be_empty && right.starts_with_other),
            starts_with_star: self.starts_with_star
                || (self.can_be_empty && right.starts_with_star),
            ends_with_sep: right.ends_with_sep || (right.can_be_empty && self.ends_with_sep),
            ends_with_other: right.ends_with_other || (right.can_be_empty && self.ends_with_other),
            ends_with_star: right.ends_with_star || (right.can_be_empty && self.ends_with_star),
            has_star: self.has_star || right.has_star,
        }
    }
}

/// What boundary or star property a witness branch must satisfy when
/// reconstructing a single failing segment for javac's error message.
#[derive(Copy, Clone)]
enum WitnessReq {
    Any,
    Empty,
    StartsWithStar,
    StartsWithOther,
    EndsWithStar,
    EndsWithOther,
    HasStar,
}

impl WitnessReq {
    fn satisfied_by(self, s: PatternSummary) -> bool {
        match self {
            Self::Any => true,
            Self::Empty => s.can_be_empty,
            Self::StartsWithStar => s.starts_with_star,
            Self::StartsWithOther => s.starts_with_other,
            Self::EndsWithStar => s.ends_with_star,
            Self::EndsWithOther => s.ends_with_other,
            Self::HasStar => s.has_star,
        }
    }
}

/// Parses one brace-expansion pattern into an arena of [`BraceNode`]s in a
/// single linear pass, returning `"mismatched braces"` on unbalanced `{`/`}`.
fn parse_brace_pattern<'a>(value: &'a str) -> Result<(Vec<BraceNode<'a>>, usize), String> {
    let mut nodes: Vec<BraceNode<'a>> = Vec::new();
    // Each stack frame holds `(completed_alternatives, current_concat_children)`.
    // Frame 0 is the root sequence (commas at depth 0 are literal text).
    let mut frames: Vec<(Vec<usize>, Vec<usize>)> = vec![(Vec::new(), Vec::new())];
    let mut lit_start = 0usize;

    let flush_lit =
        |nodes: &mut Vec<BraceNode<'a>>, seq: &mut Vec<usize>, start: usize, end: usize| {
            if start < end {
                let id = nodes.len();
                nodes.push(BraceNode::Literal(&value[start..end]));
                seq.push(id);
            }
        };

    for (i, c) in value.char_indices() {
        match c {
            '{' => {
                let (_, seq) = frames.last_mut().expect("invariant: root frame exists");
                flush_lit(&mut nodes, seq, lit_start, i);
                frames.push((Vec::new(), Vec::new()));
                lit_start = i + 1;
            }
            ',' if frames.len() > 1 => {
                let (alts, seq) = frames.last_mut().expect("invariant: frame exists");
                flush_lit(&mut nodes, seq, lit_start, i);
                let branch = finish_concat(&mut nodes, std::mem::take(seq));
                alts.push(branch);
                lit_start = i + 1;
            }
            '}' => {
                if frames.len() == 1 {
                    return Err("mismatched braces".to_string());
                }
                let (mut alts, mut seq) = frames.pop().expect("invariant: frame len > 1");
                flush_lit(&mut nodes, &mut seq, lit_start, i);
                let branch = finish_concat(&mut nodes, seq);
                alts.push(branch);
                let alt_id = if alts.len() == 1 {
                    alts[0]
                } else {
                    let id = nodes.len();
                    nodes.push(BraceNode::Alt(alts));
                    id
                };
                frames
                    .last_mut()
                    .expect("invariant: parent frame exists")
                    .1
                    .push(alt_id);
                lit_start = i + 1;
            }
            _ => {}
        }
    }
    if frames.len() != 1 {
        return Err("mismatched braces".to_string());
    }
    let (_, mut root_seq) = frames.pop().expect("invariant: root frame exists");
    flush_lit(&mut nodes, &mut root_seq, lit_start, value.len());
    let root = finish_concat(&mut nodes, root_seq);
    Ok((nodes, root))
}

fn finish_concat<'a>(nodes: &mut Vec<BraceNode<'a>>, children: Vec<usize>) -> usize {
    if children.len() == 1 {
        return children[0];
    }
    let id = nodes.len();
    nodes.push(BraceNode::Concat(children));
    id
}

/// Validates a literal slice internally (no two `*`, and every internal `*`
/// surrounded by separators where adjacent characters exist within the slice).
fn summarize_literal(lit: &str) -> Result<PatternSummary, ()> {
    if lit.is_empty() {
        return Ok(PatternSummary {
            can_be_empty: true,
            ..PatternSummary::default()
        });
    }
    let mut stars = 0usize;
    let mut prev: Option<char> = None;
    let mut chars = lit.chars().peekable();
    let mut first = None;
    let mut last = None;
    while let Some(c) = chars.next() {
        if first.is_none() {
            first = Some(c);
        }
        last = Some(c);
        if c == '*' {
            stars += 1;
            if stars > 1 {
                return Err(());
            }
            if prev.is_some_and(|p| !is_path_separator(p)) {
                return Err(());
            }
            if chars.peek().is_some_and(|&n| !is_path_separator(n)) {
                return Err(());
            }
        }
        prev = Some(c);
    }
    let first = first.expect("invariant: lit is non-empty");
    let last = last.expect("invariant: lit is non-empty");
    Ok(PatternSummary {
        can_be_empty: false,
        starts_with_sep: is_path_separator(first),
        starts_with_star: first == '*',
        starts_with_other: first != '*' && !is_path_separator(first),
        ends_with_sep: is_path_separator(last),
        ends_with_star: last == '*',
        ends_with_other: last != '*' && !is_path_separator(last),
        has_star: stars > 0,
    })
}

/// Reconstructs one failing concrete expansion in `O(N)` time by selecting
/// branches that lead to `violating` and satisfy each required property.
fn build_witness(
    nodes: &[BraceNode<'_>],
    summaries: &[PatternSummary],
    root: usize,
    violating: usize,
    overrides: &rustc_hash::FxHashMap<usize, WitnessReq>,
) -> String {
    let mut parent = vec![None; nodes.len()];
    for (id, node) in nodes.iter().enumerate() {
        match node {
            BraceNode::Literal(_) => {}
            BraceNode::Concat(children) | BraceNode::Alt(children) => {
                for &child in children {
                    parent[child] = Some(id);
                }
            }
        }
    }
    let mut on_path = vec![false; nodes.len()];
    let mut cursor = Some(violating);
    while let Some(id) = cursor {
        on_path[id] = true;
        cursor = parent[id];
    }

    let mut out = String::new();
    let mut stack: Vec<(usize, WitnessReq)> = vec![(root, WitnessReq::Any)];
    while let Some((id, req)) = stack.pop() {
        let req = overrides.get(&id).copied().unwrap_or(req);
        match &nodes[id] {
            BraceNode::Literal(s) => out.push_str(s),
            BraceNode::Alt(branches) => {
                let chosen = branches
                    .iter()
                    .copied()
                    .find(|&b| on_path[b])
                    .or_else(|| {
                        branches
                            .iter()
                            .copied()
                            .find(|&b| overrides.contains_key(&b) || req.satisfied_by(summaries[b]))
                    })
                    .or_else(|| branches.first().copied());
                if let Some(b) = chosen {
                    stack.push((b, req));
                }
            }
            BraceNode::Concat(children) => {
                let child_reqs = decompose_concat_req(children, summaries, req);
                for (child, creq) in children.iter().copied().zip(child_reqs).rev() {
                    stack.push((child, creq));
                }
            }
        }
    }
    out
}

/// Assigns per-child requirements for a `Concat` node so that the concatenated
/// witness satisfies `req`.
fn decompose_concat_req(
    children: &[usize],
    summaries: &[PatternSummary],
    req: WitnessReq,
) -> Vec<WitnessReq> {
    let mut reqs = vec![WitnessReq::Any; children.len()];
    match req {
        WitnessReq::Any => {}
        WitnessReq::Empty => reqs.fill(WitnessReq::Empty),
        WitnessReq::HasStar => {
            if let Some(idx) = children.iter().position(|&c| summaries[c].has_star) {
                reqs[idx] = WitnessReq::HasStar;
            }
        }
        WitnessReq::StartsWithStar | WitnessReq::StartsWithOther => {
            for (idx, &child) in children.iter().enumerate() {
                if req.satisfied_by(summaries[child]) {
                    reqs[idx] = req;
                    break;
                }
                reqs[idx] = WitnessReq::Empty;
            }
        }
        WitnessReq::EndsWithStar | WitnessReq::EndsWithOther => {
            for (idx, &child) in children.iter().enumerate().rev() {
                if req.satisfied_by(summaries[child]) {
                    reqs[idx] = req;
                    break;
                }
                reqs[idx] = WitnessReq::Empty;
            }
        }
    }
    reqs
}

/// Validates brace balance and `*` placement across all expansions of one
/// path-separator-delimited part of `--module-source-path` in `O(N)` time.
fn validate_brace_pattern(part: &str) -> Result<(), String> {
    let (nodes, root) = parse_brace_pattern(part)?;
    let mut summaries = vec![PatternSummary::default(); nodes.len()];
    // Nodes are created bottom-up in post-order (every child has an index < its parent),
    // so a single forward scan evaluates the entire DAG iteratively.
    let mut violation: Option<(usize, rustc_hash::FxHashMap<usize, WitnessReq>)> = None;

    for (id, node) in nodes.iter().enumerate() {
        match node {
            BraceNode::Literal(lit) => match summarize_literal(lit) {
                Ok(s) => summaries[id] = s,
                Err(()) => {
                    let mut overrides = rustc_hash::FxHashMap::default();
                    overrides.insert(id, WitnessReq::Any);
                    violation = Some((id, overrides));
                    break;
                }
            },
            BraceNode::Alt(branches) => {
                let mut acc = PatternSummary::default();
                for &b in branches {
                    acc = acc.union(summaries[b]);
                }
                summaries[id] = acc;
            }
            BraceNode::Concat(children) => {
                let mut acc = PatternSummary {
                    can_be_empty: true,
                    ..PatternSummary::default()
                };
                for (pos, &child) in children.iter().enumerate() {
                    let right = summaries[child];
                    if let Some((left_req, right_req)) = concat_violation(acc, right) {
                        let mut overrides = rustc_hash::FxHashMap::default();
                        for (&prev_child, req) in children[..pos].iter().zip(decompose_concat_req(
                            &children[..pos],
                            &summaries,
                            left_req,
                        )) {
                            overrides.insert(prev_child, req);
                        }
                        overrides.insert(child, right_req);
                        violation = Some((id, overrides));
                        break;
                    }
                    acc = acc.concat(right);
                }
                if violation.is_some() {
                    break;
                }
                summaries[id] = acc;
            }
        }
    }

    if let Some((violating, overrides)) = violation {
        let witness = build_witness(&nodes, &summaries, root, violating, &overrides);
        return Err(format!("illegal use of * in {witness}"));
    }
    if summaries[root].starts_with_star {
        let mut overrides = rustc_hash::FxHashMap::default();
        overrides.insert(root, WitnessReq::StartsWithStar);
        let witness = build_witness(&nodes, &summaries, root, root, &overrides);
        return Err(format!("illegal use of * in {witness}"));
    }
    Ok(())
}

/// Returns the pair of witness requirements `(left_req, right_req)` if
/// concatenating `left` and `right` can produce an illegal `*`, or `None`.
fn concat_violation(
    left: PatternSummary,
    right: PatternSummary,
) -> Option<(WitnessReq, WitnessReq)> {
    if left.has_star && right.has_star {
        return Some((WitnessReq::HasStar, WitnessReq::HasStar));
    }
    if right.starts_with_star {
        if left.ends_with_other {
            return Some((WitnessReq::EndsWithOther, WitnessReq::StartsWithStar));
        }
        if left.ends_with_star {
            return Some((WitnessReq::EndsWithStar, WitnessReq::StartsWithStar));
        }
    }
    if left.ends_with_star {
        if right.starts_with_other {
            return Some((WitnessReq::EndsWithStar, WitnessReq::StartsWithOther));
        }
        if right.starts_with_star {
            return Some((WitnessReq::EndsWithStar, WitnessReq::StartsWithStar));
        }
    }
    None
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

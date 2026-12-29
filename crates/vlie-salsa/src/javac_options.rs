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
    /// ([`JavacOptions::find_missing_path_elements`]). Whoever reads the
    /// build fills it, outside the database, so the check that reports them
    /// reads no file system.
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
    /// that doesn't exist, a relative one read against `base`, the
    /// directory javac runs in. javac's `Locations` reads `--module-path`,
    /// each `--patch-module`, `-classpath`, `-processorpath`, `-sourcepath`
    /// and the boot class path whatever else the compilation does,
    /// `-proc:none` included, and reports a missing element of one option
    /// once.
    pub fn find_missing_path_elements(&mut self, base: &Path) {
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
                if !base.join(element).exists() {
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
    /// Call [`JavacOptions::find_missing_path_elements`] before this method
    /// when `missing_path_elements` should preserve the raw spellings from
    /// the compiler arguments.
    pub fn resolve_paths(&mut self, base: &Path) {
        if let Some(entries) = self.processor_path.as_mut() {
            for entry in entries.iter_mut() {
                *entry = vlie_common::join_path(base, entry);
            }
        }
        for entry in &mut self.module_path {
            *entry = vlie_common::join_path(base, entry);
        }
        for (_, paths) in &mut self.patch_modules {
            for entry in paths.iter_mut() {
                *entry = vlie_common::join_path(base, entry);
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
    name.split('.').all(|part| {
        let mut chars = part.chars();
        chars
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
            && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
            && !RESERVED.contains(&part)
    })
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
    /// defaults otherwise (`vlie_common::javac_default_lint`), then adds each
    /// category an `-Xlint:<category>` names and removes each one only an
    /// `-Xlint:-<category>` names (`Lint.initializeRootIfNeeded`). The
    /// `options` warnings are reported outside `Lint`, by `Arguments` and
    /// `Modules`, unless `Options.isLintDisabled` says the category is off:
    /// under `-Xlint:none` or `-Xlint:-options`. The `path` warnings come
    /// from the file manager's `Locations`, which reports them only where
    /// `Options.isLintSet("path")` holds: `-Xlint:path`, or `-Xlint` or
    /// `-Xlint:all` without `-Xlint:-path`.
    pub fn enables(
        &self,
        category: &str,
        release: vlie_common::JavaVersion,
        preview: bool,
    ) -> bool {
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
        !self.none && vlie_common::javac_default_lint(category, release, preview)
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
    /// `-XDallowStaticInterfaceMethods`, which javac 25 reads nowhere.
    pub allow_static_interface_methods: bool,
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
            "allowStaticInterfaceMethods" => self.allow_static_interface_methods = true,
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
            let takes_value = vlie_common::javac_option_takes_value(name);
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
    /// directory is read against `base`, the directory javac runs in.
    pub fn patched_module(&self, file: &Path, base: &Path) -> Option<&SmolStr> {
        self.patch_modules.iter().find_map(|(module, dirs)| {
            dirs.iter()
                .any(|dir| {
                    let joined = base.join(dir);
                    file.starts_with(&joined)
                        || std::fs::canonicalize(&joined)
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
    let is_separator = |c: char| c == '/' || c == std::path::MAIN_SEPARATOR;
    let mut segments = Vec::new();
    for part in value.split(separator) {
        if let Err(reason) = expand_braces(part, &mut segments) {
            return Some(reason);
        }
    }
    for segment in &segments {
        let Some(start) = segment.find('*') else {
            continue;
        };
        let illegal = || Some(format!("illegal use of * in {segment}"));
        if !segment[..start]
            .chars()
            .next_back()
            .is_some_and(is_separator)
        {
            return illegal();
        }
        let rest = &segment[start + 1..];
        if !rest.is_empty() && (!rest.starts_with(is_separator) || rest.contains('*')) {
            return illegal();
        }
    }
    None
}

/// Upper bound on brace-expanded segments of one `--module-source-path`
/// option. Real projects expand a handful of source-root alternatives; a
/// crafted `{a,b}{a,b}...` pattern would otherwise grow exponentially and
/// exhaust memory (`REQ-9889`).
const MAX_MODULE_SOURCE_PATH_EXPANSIONS: usize = 4096;

/// Expands the `{a,b}` alternatives of one module source path segment into
/// `out`, as javac's `expandBraces` does, using an explicit worklist and a
/// cap so adversarial input cannot overflow the stack or exhaust memory.
fn expand_braces(value: &str, out: &mut Vec<String>) -> Result<(), String> {
    let mismatched = || "mismatched braces".to_string();
    let mut stack = vec![value.to_string()];
    while let Some(current) = stack.pop() {
        let Some(open) = current.find(['{', '}']) else {
            if out.len() >= MAX_MODULE_SOURCE_PATH_EXPANSIONS {
                return Err("module source path brace expansion exceeds limit".to_string());
            }
            out.push(current);
            continue;
        };
        if current[open..].starts_with('}') {
            return Err(mismatched());
        }
        let mut depth = 0usize;
        let mut close = None;
        for (i, c) in current[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close = close.ok_or_else(mismatched)?;
        let (prefix, suffix) = (&current[..open], &current[close + 1..]);
        let mut parts = Vec::new();
        let mut depth = 0usize;
        let mut start = open + 1;
        for (i, c) in current[open + 1..close].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                ',' if depth == 0 => {
                    parts.push(&current[start..open + 1 + i]);
                    start = open + 2 + i;
                }
                _ => {}
            }
        }
        parts.push(&current[start..close]);
        if out.len().saturating_add(stack.len()).saturating_add(parts.len())
            > MAX_MODULE_SOURCE_PATH_EXPANSIONS
        {
            return Err("module source path brace expansion exceeds limit".to_string());
        }
        for part in parts.into_iter().rev() {
            stack.push(format!("{prefix}{part}{suffix}"));
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> JavacOptions {
        JavacOptions::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn hidden_options_read_as_javac_reads_them() {
        let options = parse(&[
            "-XDforcePreview",
            "-XDfind=all,-diamond",
            "-XDuseBeforeDeclarationWarning",
            "-XDrawDiagnostics",
            "Unknown.Package",
        ]);
        let hidden = &options.hidden;
        assert!(hidden.force_preview);
        assert!(hidden.finds("local") && hidden.finds("lambda"));
        assert!(!hidden.finds("diamond"));
        assert!(hidden.enables("-XDfind=method"));
        assert!(!hidden.enables("-XDfind=diamond"));
        assert!(hidden.enables("-XDuseBeforeDeclarationWarning"));
        assert!(!hidden.enables("-XDwarnOnAccessToMembers"));
        assert!(!parse(&["-Xlint:all"]).hidden.enables("-XDfind=local"));
    }

    #[test]
    fn separate_and_inline_values_read_alike() {
        let separate = parse(&["--add-modules", "a,b", "--module-path", "x.jar"]);
        let inline = parse(&["--add-modules=a,b", "--module-path=x.jar"]);
        assert_eq!(separate, inline);
        assert_eq!(separate.add_modules, ["a", "b"]);
        assert_eq!(separate.module_path, [PathBuf::from("x.jar")]);
        assert_eq!(
            parse(&["-p", "x.jar"]).module_path,
            [PathBuf::from("x.jar")]
        );
    }

    #[test]
    fn add_options_accumulate_and_limit_modules_keeps_the_last() {
        let options = parse(&[
            "--add-modules",
            "a",
            "--add-modules=ALL-MODULE-PATH",
            "--limit-modules",
            "java.base",
            "--limit-modules=java.sql,java.xml",
            "--add-reads",
            "m=ALL-UNNAMED",
            "--add-exports",
            "m/p=ALL-UNNAMED,n",
            "--add-exports=m/q=n",
            "--enable-preview",
        ]);
        assert_eq!(options.add_modules, ["a", "ALL-MODULE-PATH"]);
        assert_eq!(
            options.limit_modules,
            Some(vec![SmolStr::new("java.sql"), SmolStr::new("java.xml")])
        );
        assert_eq!(
            options.add_reads,
            [(SmolStr::new("m"), vec![SmolStr::new("ALL-UNNAMED")])]
        );
        assert!(options.exports_to_unnamed("m", "p"));
        assert!(!options.exports_to_unnamed("m", "q"));
        assert!(options.enable_preview);
    }

    #[test]
    fn encoding_werror_and_the_boot_class_path_are_read() {
        let options = parse(&["-encoding", "Cp1252", "-Werror", "-Xbootclasspath:"]);
        assert_eq!(options.encoding.as_deref(), Some("Cp1252"));
        assert!(options.werror);
        assert_eq!(options.boot_class_path, Some(Vec::new()));
        let options = parse(&["--boot-class-path=a.jar", "-Xbootclasspath/a:b.jar"]);
        assert_eq!(options.boot_class_path, Some(vec![PathBuf::from("a.jar")]));
        assert_eq!(
            parse(&["-bootclasspath", ""]).boot_class_path,
            Some(Vec::new())
        );
        assert!(parse(&["-nowarn"]).nowarn);
        assert!(!parse(&["-Werror"]).nowarn);
    }

    /// ADR-0675: a doclint group is on in Vlie where javac's
    /// `Messages.Options.isEnabled` enables it at every access level.
    #[test]
    fn doclint_options_enable_a_group_at_every_access_level() {
        let on = |args: &[&str], group: &str| parse(args).doclint.enables_everywhere(group);
        assert!(!on(&[], "syntax"));
        assert!(on(&["-Xdoclint"], "syntax"));
        assert!(on(&["-Xdoclint"], "missing"));
        assert!(on(&["-Xdoclint:all"], "missing"));
        assert!(on(&["-Xdoclint:syntax"], "syntax"));
        assert!(!on(&["-Xdoclint:syntax"], "missing"));
        // elasticsearch's build.
        assert!(on(&["-Xdoclint:all", "-Xdoclint:-missing"], "syntax"));
        assert!(!on(&["-Xdoclint:all", "-Xdoclint:-missing"], "missing"));
        assert!(!on(&["-Xdoclint:all,-missing"], "missing"));
        // A narrower access level leaves private declarations unchecked.
        assert!(!on(&["-Xdoclint:all/protected"], "syntax"));
        assert!(on(&["-Xdoclint:all/private"], "syntax"));
        assert!(!on(&["-Xdoclint:none"], "syntax"));
        assert!(on(&["-Xdoclint", "-Xdoclint:none"], "syntax"));
    }

    #[test]
    fn a_module_source_path_javac_rejects_takes_no_effect() {
        let options = parse(&["--module-source-path=abc*def"]);
        assert_eq!(options.module_source_path, None);
        assert_eq!(
            options.rejected,
            [(
                SmolStr::new("--module-source-path"),
                "illegal use of * in abc*def".to_string()
            )]
        );
        for accepted in ["src/*/java", "src/*", "{a,b}/*/src", "m=x/y", "src"] {
            let options = parse(&["--module-source-path", accepted]);
            assert_eq!(options.module_source_path.as_deref(), Some(accepted));
            assert!(options.rejected.is_empty(), "{accepted}");
        }
        for rejected in ["*/src", "a/*/b/*", "a/*x", "{a,b/*", "a}/*"] {
            assert!(
                !parse(&["--module-source-path", rejected])
                    .rejected
                    .is_empty(),
                "{rejected}"
            );
        }
    }

    #[test]
    fn processing_and_module_options_are_read() {
        let options = parse(&[
            "-processor",
            "a.P,b.Q",
            "-proc:only",
            "-Afoo=1",
            "-Abar",
            "-Xplugin:Name arg",
            "--processor-module-path",
            "mods",
            "-processorpath",
            "x.jar",
            "-m",
            "m1,m2",
            "--add-opens",
            "a/b=c",
            "-source",
            "1.5",
            "-target",
            "1.5",
        ]);
        assert_eq!(
            options.processors,
            Some(vec![SmolStr::new("a.P"), SmolStr::new("b.Q")])
        );
        assert_eq!(options.proc.as_deref(), Some("only"));
        assert_eq!(options.processor_options, ["foo", "bar"]);
        assert_eq!(options.plugins[0].name, "Name");
        assert_eq!(options.plugins[0].args, ["arg"]);
        assert_eq!(options.processor_path, Some(vec![PathBuf::from("x.jar")]));
        assert!(options.processor_module_path);
        assert_eq!(
            parse(&["-processorpath", ""]).processor_path,
            Some(Vec::new())
        );
        assert_eq!(
            options.modules_to_compile,
            Some(vec![SmolStr::new("m1"), SmolStr::new("m2")])
        );
        assert!(options.add_opens);
        assert_eq!(options.source.as_deref(), Some("1.5"));
        assert_eq!(options.target.as_deref(), Some("1.5"));
    }

    #[test]
    fn the_system_modules_option_is_read() {
        assert_eq!(parse(&["--system", "none"]).system.as_deref(), Some("none"));
        assert_eq!(
            parse(&["--system=/opt/jdk17"]).system.as_deref(),
            Some("/opt/jdk17")
        );
        assert_eq!(parse(&["-source", "17"]).system, None);
    }

    #[test]
    fn patch_modules_accumulate_and_place_the_files_under_their_paths() {
        let options = parse(&[
            "--patch-module",
            "java.base=a:b",
            "--patch-module=m=/abs/c",
            "--module-source-path",
            "src",
        ]);
        assert_eq!(
            options.patch_modules,
            [
                (
                    SmolStr::new("java.base"),
                    vec![PathBuf::from("a"), PathBuf::from("b")]
                ),
                (SmolStr::new("m"), vec![PathBuf::from("/abs/c")]),
            ]
        );
        assert_eq!(options.module_source_path.as_deref(), Some("src"));
        let base = Path::new("/work");
        assert_eq!(
            options.patched_module(Path::new("/work/b/java/lang/Object.java"), base),
            Some(&SmolStr::new("java.base"))
        );
        assert_eq!(
            options.patched_module(Path::new("/abs/c/p/C.java"), base),
            Some(&SmolStr::new("m"))
        );
        assert_eq!(
            options.patched_module(Path::new("/work/ab/X.java"), base),
            None
        );
    }

    #[test]
    fn profile_keeps_a_name_javac_knows() {
        assert_eq!(
            parse(&["-profile", "compact2"]).profile,
            Some(Profile::Compact2)
        );
        assert_eq!(parse(&["-profile", "full"]).profile, None);
        assert_eq!(Profile::Compact1.value(), 1);
    }

    #[test]
    fn the_source_path_is_read_in_each_form() {
        let dirs = Some(vec![PathBuf::from("a"), PathBuf::from("b")]);
        let list = std::env::join_paths(["a", "b"])
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(parse(&["-sourcepath", &list]).source_path, dirs);
        assert_eq!(parse(&["--source-path", &list]).source_path, dirs);
        assert_eq!(parse(&[&format!("--source-path={list}")]).source_path, dirs);
        assert_eq!(parse(&["-sourcepath", ""]).source_path, Some(Vec::new()));
        assert_eq!(parse(&["-classpath", "a"]).source_path, None);
    }

    /// REQ-6960: a class path element javac doesn't find is reported, as
    /// javac's `-Xlint:path` example `-classpath DoesNotExist` shows.
    #[test]
    fn a_missing_class_path_element_is_found() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("lib")).unwrap();
        for option in ["-classpath", "-cp", "--class-path"] {
            let mut options = parse(&[option, "lib:DoesNotExist"]);
            options.find_missing_path_elements(dir.path());
            assert_eq!(
                options.missing_path_elements,
                [PathBuf::from("DoesNotExist")],
                "{option}"
            );
        }
    }

    #[test]
    fn compact_method_diagnostics_follow_xdiags_and_raw_diagnostics() {
        assert!(parse(&[]).compact_method_diags());
        assert!(!parse(&["-Xdiags:verbose"]).compact_method_diags());
        assert!(!parse(&["-XDrawDiagnostics"]).compact_method_diags());
        assert!(parse(&["-XDrawDiagnostics", "-Xdiags:compact"]).compact_method_diags());
        assert!(parse(&["-Xdiags:verbose", "-Xdiags:compact"]).compact_method_diags());
        assert!(!parse(&["-Xdiags:compact", "-Xdiags:verbose"]).compact_method_diags());
        assert_eq!(parse(&["-Xdiags:other"]).diags, None);
    }

    #[test]
    fn options_it_does_not_read_are_skipped_with_their_values() {
        let options = parse(&["-Xlint:all", "-encoding", "UTF-8", "--add-modules", "a"]);
        assert_eq!(options.add_modules, ["a"]);
    }

    /// javac's `SOURCEFILE` option takes a word that is a name, or a module
    /// and a name, as a class name; an option's own value never is one.
    #[test]
    fn a_name_operand_is_a_class_name_and_an_options_value_is_not() {
        let options = parse(&[
            "-d",
            "out",
            "--release=17",
            "-cp",
            "lib",
            "UnknownClass",
            "m/p.C",
            "A.java",
            "class",
            "a-b",
        ]);
        assert_eq!(options.class_names, ["UnknownClass", "m/p.C"]);
        assert!(!options.requests_processing());
        assert!(parse(&["-Xprint"]).requests_processing());
        assert!(parse(&["-AunknownOption=1"]).requests_processing());
    }

    /// REQ-1289: the lint categories a compilation enables are the ones
    /// javac's root `Lint` builds from its options, release and preview
    /// setting (`Lint.initializeRootIfNeeded`).
    #[test]
    fn lint_categories_follow_javacs_root_lint() {
        use vlie_common::JavaVersion;
        let at = |args: &[&str], category: &str, release: u8, preview: bool| {
            parse(args)
                .lint
                .enables(category, JavaVersion(release), preview)
        };
        // Defaults: `dep-ann` from 9, `strictfp` from 17, `preview` only
        // while preview is off, and nothing off the default list.
        assert!(!at(&[], "dep-ann", 8, false));
        assert!(at(&[], "dep-ann", 9, false));
        assert!(!at(&[], "strictfp", 16, false));
        assert!(at(&[], "strictfp", 17, false));
        assert!(at(&[], "preview", 25, false));
        assert!(!at(&[], "preview", 25, true));
        assert!(!at(&[], "unchecked", 25, false));
        // A named category is on at any release, and `-Xlint:-x` turns a
        // default one off.
        assert!(at(&["-Xlint:dep-ann"], "dep-ann", 8, false));
        assert!(at(&["-Xlint:unchecked,rawtypes"], "rawtypes", 25, false));
        assert!(!at(&["-Xlint:-removal"], "removal", 25, false));
        // `-Xlint` and `-Xlint:all` turn every category on, less the ones
        // only `-Xlint:-x` names; naming a category wins over removing it.
        assert!(at(&["-Xlint"], "serial", 8, false));
        assert!(!at(&["-Xlint:all", "-Xlint:-serial"], "serial", 25, false));
        assert!(at(&["-Xlint:-serial,serial"], "serial", 25, false));
        // `-Xlint:none` turns every default off but keeps a named one, and
        // `-Xlint:all` wins over it.
        assert!(!at(&["-Xlint:none"], "removal", 25, false));
        assert!(at(&["-Xlint:none", "-Xlint:removal"], "removal", 25, false));
        assert!(at(&["-Xlint:none", "-Xlint:all"], "removal", 25, false));
        // An alias names its category.
        assert!(!at(&["-Xlint:-synchronization"], "identity", 25, false));
        // `options` is on unless `-Xlint:none` or `-Xlint:-options` says it
        // is off, even where it is also named (`Options.isLintDisabled`).
        assert!(at(&[], "options", 8, false));
        assert!(!at(&["-Xlint:-options"], "options", 8, false));
        assert!(!at(&["-Xlint:none", "-Xlint:options"], "options", 8, false));
    }

    #[test]
    fn output_dir_reads_last_dash_d_and_is_none_without_it() {
        assert_eq!(parse(&["-Xlint:all"]).output_dir, None);
        assert_eq!(parse(&["-d", "out"]).output_dir, Some(PathBuf::from("out")));
        assert_eq!(
            parse(&["-d", "first", "-d", "second"]).output_dir,
            Some(PathBuf::from("second"))
        );
        assert_eq!(parse(&["-d", ""]).output_dir, Some(PathBuf::new()));
    }

    #[test]
    fn resolve_paths_resolves_relative_entries_against_base() {
        let base = Path::new("/workspace/app");
        let abs = PathBuf::from("/abs/lib.jar");
        let pp = std::env::join_paths([Path::new("lib/lombok.jar"), abs.as_path()])
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut options = parse(&[
            "-processorpath",
            &pp,
            "--module-path",
            "mods/dep.jar",
            "--patch-module",
            "java.base=libs/stub.jar",
        ]);
        options.find_missing_path_elements(base);
        assert_eq!(
            options.missing_path_elements,
            [
                PathBuf::from("mods/dep.jar"),
                PathBuf::from("libs/stub.jar"),
                PathBuf::from("lib/lombok.jar"),
                abs.clone(),
            ]
        );
        options.resolve_paths(base);
        assert_eq!(
            options.processor_path,
            Some(vec![base.join("lib/lombok.jar"), abs])
        );
        assert_eq!(options.module_path, [base.join("mods/dep.jar")]);
        assert_eq!(
            options.patch_modules,
            [(SmolStr::new("java.base"), vec![base.join("libs/stub.jar")])]
        );
    }

    #[test]
    fn deprecation_and_warnunchecked_enable_their_lint_categories() {
        use vlie_common::JavaVersion;
        let dep = parse(&["-Xlint:none", "-deprecation"]);
        assert!(dep.lint.enables("deprecation", JavaVersion(25), false));
        assert!(!dep.lint.enables("unchecked", JavaVersion(25), false));

        let unchk = parse(&["-Xlint:none", "-warnunchecked"]);
        assert!(unchk.lint.enables("unchecked", JavaVersion(25), false));
        assert!(!unchk.lint.enables("deprecation", JavaVersion(25), false));
    }

    #[test]
    fn adversarial_module_source_path_braces_are_rejected_without_overflow() {
        // Exponential expansion: 2^15 = 32768 combinations would blow up
        // without a cap.
        let exponential = "{a,b}".repeat(15);
        let parsed = parse(&["--module-source-path", &exponential]);
        assert!(parsed.module_source_path.is_none());
        assert!(!parsed.rejected.is_empty());

        // Deeply nested braces must not overflow the stack.
        let nested = format!("{}a{}", "{".repeat(500), "}".repeat(500));
        let parsed = parse(&["--module-source-path", &nested]);
        assert!(parsed.rejected.is_empty());
        assert_eq!(parsed.module_source_path.as_deref(), Some(nested.as_str()));
    }

    #[test]
    fn is_java_name_validates_identifiers_and_keywords() {
        assert!(is_java_name("Foo"));
        assert!(is_java_name("com.example._Inner$1"));
        assert!(!is_java_name(""));
        assert!(!is_java_name("123Bad"));
        assert!(!is_java_name("com..Foo"));
        assert!(!is_java_name("com.class.Foo"));
        assert!(!is_java_name("_"));
        assert!(!is_java_name("true"));
        assert!(!is_java_name("false"));
        assert!(!is_java_name("null"));
    }

    #[test]
    fn malformed_and_trailing_options_do_not_panic() {
        // Trailing options without values terminate cleanly.
        let trailing = parse(&["-d"]);
        assert_eq!(trailing.output_dir, None);
        let trailing_exports = parse(&["--add-exports"]);
        assert!(trailing_exports.add_exports.is_empty());

        // Malformed structured options are ignored without panicking.
        let malformed = parse(&[
            "--add-exports=no_slash_or_eq",
            "--add-reads=missing_eq",
            "--patch-module==empty_module",
            "-Xplugin:",
            "-A",
        ]);
        assert!(malformed.add_exports.is_empty());
        assert!(malformed.add_reads.is_empty());
        assert!(malformed.patch_modules.is_empty());
        assert!(malformed.plugins.is_empty());
        assert!(malformed.processor_options.is_empty());

        // Profile names and values round-trip.
        for (profile, name, value) in [
            (Profile::Compact1, "compact1", 1),
            (Profile::Compact2, "compact2", 2),
            (Profile::Compact3, "compact3", 3),
        ] {
            assert_eq!(Profile::from_name(name), Some(profile));
            assert_eq!(profile.name(), name);
            assert_eq!(profile.value(), value);
        }

        // Named target exports check.
        let exports = parse(&["--add-exports=java.base/sun.misc=my.mod"]);
        assert!(exports.exports_to("java.base", "sun.misc", "my.mod"));
        assert!(!exports.exports_to("java.base", "sun.misc", "other.mod"));

        // Duplicate missing classpath elements are reported once per option.
        let dir = tempfile::tempdir().unwrap();
        let mut dup = parse(&["-cp", "missing.jar:missing.jar"]);
        dup.find_missing_path_elements(dir.path());
        assert_eq!(dup.missing_path_elements, [PathBuf::from("missing.jar")]);
    }
}

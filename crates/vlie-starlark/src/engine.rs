// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Loading a processor plugin and calling it under a budget (ADR-0686).

use std::cell::Cell;
use std::sync::OnceLock;

use smol_str::SmolStr;
use starlark::environment::{FrozenModule, Globals, LibraryExtension, Module};
use starlark::eval::Evaluator;
use starlark::syntax::{AstModule, Dialect};
use starlark::values::structs::FrozenStructRef;
use starlark::values::{FrozenValue, OwnedFrozenValue, Value};

use crate::api::{CallError, ClassDecl, LocalKind, PluginFailure, PluginOutput};
use crate::convert;
use crate::manifest::{MAX_SOURCE_BYTES, Manifest, ManifestError, PluginManifest};
use crate::values;

/// The constructors every plugin sees.
const PRELUDE: &str = include_str!("prelude.star");

/// The deepest call stack an evaluation may build, which bounds recursion.
const MAX_CALL_STACK: usize = 200;

/// The deepest a source may nest: the tokens of an expression, summed over the
/// brackets and the lambdas it sits in, and the blocks and `elif` branches
/// around it. The parser and the compiler recurse on a source's shape, so an
/// unbounded chain (`1 + 1 + ...`, `[[[...]]]`) overflows the native stack
/// and aborts the process, which no budget or `catch_unwind` contains.
pub(crate) const MAX_EXPRESSION_DEPTH: usize = 500;

/// Refuses a `source` that nests deeper than [`MAX_EXPRESSION_DEPTH`], and an
/// f-string, whose expressions the parser reads before it finds that
/// [`dialect`] has none. It walks the tokens as the parser's lexer splits
/// them, so what looks nested inside a string or a comment isn't.
fn check_nesting(name: &str, source: &str) -> Result<(), LoadError> {
    let bytes = source.as_bytes();
    let mut nesting = Nesting::default();
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        match byte {
            b' ' | b'\t' | b'\r' => i += 1,
            b'\n' => {
                nesting.end_line(bytes, i + 1);
                i += 1;
            }
            b'#' => i += line_length(&bytes[i..]),
            // The line goes on after the line end.
            b'\\' if bytes[i + 1..].starts_with(b"\n") => i += 2,
            b'\\' if bytes[i + 1..].starts_with(b"\r\n") => i += 3,
            b'"' | b'\'' => {
                i += string_length(&bytes[i..]);
                nesting.token();
            }
            b'(' | b'[' | b'{' => {
                nesting.open();
                i += 1;
            }
            b')' | b']' | b'}' => {
                nesting.close();
                i += 1;
            }
            b',' | b';' | b':' => {
                nesting.separator(byte);
                i += 1;
            }
            c if is_word(c) => {
                let start = i;
                i += bytes[i..].iter().take_while(|&&c| is_word(c)).count();
                let word = &bytes[start..i];
                if matches!(word, b"f" | b"fr") && matches!(bytes.get(i), Some(b'"' | b'\'')) {
                    let line = 1 + source[..start].matches('\n').count();
                    return Err(LoadError::Starlark(format!(
                        "{name}:{line}: a string can't be an f-string; use `format()`"
                    )));
                }
                nesting.word(word);
            }
            _ => {
                nesting.token();
                i += 1;
            }
        }
        if nesting.depth() > MAX_EXPRESSION_DEPTH {
            return Err(LoadError::TooDeep);
        }
    }
    Ok(())
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The length of `text` up to its first line end.
fn line_length(text: &[u8]) -> usize {
    text.iter()
        .position(|byte| *byte == b'\n')
        .unwrap_or(text.len())
}

/// The length of the string literal `text` starts with, up to the line end or
/// the end of the source when nothing closes it.
fn string_length(text: &[u8]) -> usize {
    let quote = text[0];
    let triple = text.starts_with(&[quote; 3]);
    let mut i = if triple { 3 } else { 1 };
    while i < text.len() {
        if text[i] == b'\\' {
            // An escaped line end continues the string, also one of two bytes.
            i += if text[i + 1..].starts_with(b"\r\n") {
                3
            } else {
                2
            };
        } else if triple && text[i..].starts_with(&[quote; 3]) {
            return i + 3;
        } else if !triple && (text[i] == quote || text[i] == b'\n') {
            return i + 1;
        } else {
            i += 1;
        }
    }
    text.len()
}

/// How deep the parser is in a source, counted token by token.
#[derive(Default)]
struct Nesting {
    /// The indented blocks around the statement.
    blocks: Vec<Block>,
    /// The `elif` branches of the statements around the statement, each of
    /// which the parser reads inside the one before it.
    branches: usize,
    /// Whether the next word starts a statement.
    at_statement: bool,
    /// The levels of the open brackets.
    brackets: Vec<Level>,
    /// The depth of the levels in `brackets`, each with its bracket.
    outer: usize,
    level: Level,
}

/// An indented block, or the top level, whose indentation is 0.
struct Block {
    indentation: usize,
    /// The `elif` branches so far of the block's current statement.
    branches: usize,
}

/// The depth within one pair of brackets, or outside all.
#[derive(Default)]
struct Level {
    /// The tokens since the last separator.
    run: usize,
    /// The depth of the lambdas whose body is being read.
    held: usize,
    /// The lambdas whose parameters are being read, each up to its `:`.
    parameters: usize,
}

impl Nesting {
    fn depth(&self) -> usize {
        self.blocks.len() + self.branches + self.outer + self.level.held + self.level.run
    }

    fn token(&mut self) {
        self.at_statement = false;
        self.level.run += 1;
    }

    fn word(&mut self, word: &[u8]) {
        if self.at_statement
            && let Some(block) = self.blocks.last_mut()
        {
            if word == b"elif" {
                block.branches += 1;
                self.branches += 1;
            } else if word != b"else" {
                self.branches -= std::mem::take(&mut block.branches);
            }
        }
        self.token();
        if word == b"lambda" {
            self.level.held += std::mem::take(&mut self.level.run);
            self.level.parameters += 1;
        }
    }

    fn separator(&mut self, separator: u8) {
        self.level.run = 0;
        if self.level.parameters == 0 {
            self.level.held = 0;
        } else if separator == b':' {
            self.level.parameters -= 1;
        }
    }

    fn open(&mut self) {
        self.token();
        let level = std::mem::take(&mut self.level);
        self.outer += level.run + level.held;
        self.brackets.push(level);
    }

    fn close(&mut self) {
        if let Some(level) = self.brackets.pop() {
            self.outer -= level.run + level.held;
            self.level = level;
        }
    }

    /// Ends the statement at a line end outside brackets. `bytes` continue at
    /// `next` with the next line, whose indentation says which blocks end.
    fn end_line(&mut self, bytes: &[u8], next: usize) {
        if !self.brackets.is_empty() {
            return;
        }
        self.level = Level::default();
        let rest = &bytes[next..];
        let indentation = rest
            .iter()
            .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
            .count();
        if matches!(rest.get(indentation), None | Some(b'\n' | b'#')) {
            return;
        }
        self.at_statement = true;
        while let Some(ended) = self.blocks.pop_if(|block| block.indentation > indentation) {
            self.branches -= ended.branches;
        }
        if self
            .blocks
            .last()
            .is_none_or(|block| block.indentation < indentation)
        {
            self.blocks.push(Block {
                indentation,
                branches: 0,
            });
        }
    }
}

/// How much a plugin may do in one call: ticks, one per function call and
/// per loop or comprehension iteration, and the peak bytes its heap holds.
/// The evaluator checks both every thousand ticks and when a call ends, so
/// the same input has the same outcome on every machine.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Budget {
    pub ticks: u64,
    pub heap_bytes: usize,
}

/// The tick budget is ten times the most one Lombok call takes over the
/// Lombok gold fixtures and corpus projects, and the heap budget is far above
/// their peak; SPC-0330 records the figures.
impl Default for Budget {
    fn default() -> Self {
        Budget {
            ticks: 82_430,
            heap_bytes: 10 * 1024 * 1024,
        }
    }
}

/// Why a `.star` file couldn't be loaded as a plugin.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// A host already contains an extension with this manifest id.
    #[error("another extension already has id `{0}`")]
    DuplicateId(SmolStr),
    #[error("{0}")]
    Starlark(String),
    #[error("the file assigns no `PLUGIN`, or `PLUGIN` isn't a `plugin(...)` value: {0}")]
    NoPlugin(String),
    #[error("the file ran past its budget while loading")]
    Budget,
    #[error("{0}")]
    Manifest(#[from] ManifestError),
    #[error("the extension holds no plugin")]
    NotPlugin,
    #[error("the source is larger than {MAX_SOURCE_BYTES} bytes")]
    TooLarge,
    #[error("the source nests more than {MAX_EXPRESSION_DEPTH} tokens deep")]
    TooDeep,
}

/// A loaded processor plugin.
pub struct Extension {
    manifest: Manifest,
    // The manifest's own plugin table, which only a plugin's manifest has.
    plugin: PluginManifest,
    annotations: Vec<SmolStr>,
    local_types: Vec<(SmolStr, LocalKind)>,
    helpers: Vec<SmolStr>,
    stripped_elements: Vec<SmolStr>,
    sneaky_throws_annotations: Vec<SmolStr>,
    members: OwnedFrozenValue,
}

impl std::fmt::Debug for Extension {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Extension")
            .field("manifest", &self.manifest)
            .field("annotations", &self.annotations)
            .finish_non_exhaustive()
    }
}

pub(crate) fn globals() -> &'static Globals {
    static GLOBALS: OnceLock<Globals> = OnceLock::new();
    GLOBALS.get_or_init(|| Globals::extended_by(&[LibraryExtension::StructType]))
}

/// One symbol plugin code can name: a host global or a public symbol of the
/// prelude.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct ExposedSymbol {
    /// The name plugin code calls it by.
    pub(crate) name: String,
    /// The names of the parameters it takes, when it is a function or a type
    /// with a constructor.
    pub(crate) parameters: Vec<String>,
    /// The names of the members reached through it, when it is a namespace
    /// or a type.
    pub(crate) members: Vec<String>,
}

/// Every symbol the host exposes to plugin code, by name: the host globals
/// and the prelude's public symbols, each with the parameters and members
/// its own documentation states. The prelude is loaded as a plugin's load
/// does, and a prelude that doesn't load is an error, never a shorter list.
#[cfg(test)]
pub(crate) fn exposed_symbols() -> Result<Vec<ExposedSymbol>, LoadError> {
    let prelude = prelude()?;
    Ok(symbols_of(globals(), Some(prelude)))
}

/// Every symbol the host exposes to repository rule files: the sandboxed host
/// globals without the plugin prelude, extracted with the same walk as
/// [`exposed_symbols`] so both sandbox checks cannot drift.
#[cfg(test)]
pub(crate) fn exposed_rule_symbols() -> Vec<ExposedSymbol> {
    symbols_of(globals(), None)
}

#[cfg(test)]
fn symbols_of(globals: &Globals, prelude: Option<&FrozenModule>) -> Vec<ExposedSymbol> {
    use starlark::docs::{DocFunction, DocItem, DocMember};

    fn parameters(function: &DocFunction) -> Vec<String> {
        let params = &function.params;
        params
            .pos_only
            .iter()
            .chain(&params.pos_or_named)
            .chain(&params.args)
            .chain(&params.named_only)
            .chain(&params.kwargs)
            .map(|param| param.name.clone())
            .collect()
    }

    let prelude_members = prelude
        .map(|module| module.documentation().members)
        .unwrap_or_default();
    let mut symbols: Vec<ExposedSymbol> = globals
        .documentation()
        .members
        .into_iter()
        .chain(prelude_members)
        .map(|(name, item)| {
            let (parameters, members) = match &item {
                DocItem::Member(DocMember::Function(function)) => {
                    (parameters(function), Vec::new())
                }
                DocItem::Member(DocMember::Property(_)) => (Vec::new(), Vec::new()),
                DocItem::Type(ty) => (
                    ty.constructor.as_ref().map(parameters).unwrap_or_default(),
                    ty.members.keys().cloned().collect(),
                ),
                DocItem::Module(module) => (Vec::new(), module.members.keys().cloned().collect()),
            };
            ExposedSymbol {
                name,
                parameters,
                members,
            }
        })
        .collect();
    // A name the documentation leaves out is still a name Starlark code can
    // use, so it is listed too, with nothing known about it.
    let prelude_names: Vec<String> = prelude
        .map(|module| {
            module
                .names()
                .map(|name| name.as_str().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let undocumented: Vec<String> = globals
        .names()
        .map(|name| name.as_str().to_owned())
        .chain(prelude_names)
        .filter(|name| !symbols.iter().any(|symbol| symbol.name == *name))
        .collect();
    symbols.extend(undocumented.into_iter().map(|name| ExposedSymbol {
        name,
        parameters: Vec::new(),
        members: Vec::new(),
    }));
    symbols.sort_by(|a, b| a.name.cmp(&b.name));
    symbols.dedup_by(|a, b| a.name == b.name);
    symbols
}

/// The dialect every evaluation parses: the standard one without `load`, so
/// an extension is the one file its manifest names.
fn dialect() -> Dialect {
    Dialect {
        enable_load: false,
        ..Dialect::Standard
    }
}

/// Parses `source` as the file `name`, refusing one past the size and depth
/// bounds before the parser recurses into it.
///
/// # Errors
///
/// Returns [`LoadError::TooLarge`], [`LoadError::TooDeep`] or the syntax
/// error.
pub fn parse(name: &str, source: &str) -> Result<AstModule, LoadError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(LoadError::TooLarge);
    }
    check_nesting(name, source)?;
    AstModule::parse(name, source.to_owned(), &dialect())
        .map_err(|e| LoadError::Starlark(e.to_string()))
}

/// Puts `budget`'s limits and the call-stack limit on `eval`. The evaluator
/// refuses a limit of zero, so a budget of no ticks or no bytes is a failure
/// here, before anything runs.
///
/// # Errors
///
/// Returns the limit `budget` leaves no room under.
pub fn limit(eval: &mut Evaluator<'_, '_, '_>, budget: Budget) -> Result<(), PluginFailure> {
    if budget.heap_bytes == 0 {
        return Err(PluginFailure::HeapBudget(0));
    }
    if budget.ticks == 0 {
        return Err(PluginFailure::StepBudget(0));
    }
    let refused = |e: &dyn std::fmt::Display| PluginFailure::Error(e.to_string());
    eval.set_max_callstack_size(MAX_CALL_STACK)
        .map_err(|e| refused(&e))?;
    eval.set_max_heap_size(budget.heap_bytes)
        .map_err(|e| refused(&e))?;
    eval.set_max_tick_count(budget.ticks)
        .map_err(|e| refused(&e))
}

/// The failure for the limit of `budget` that `eval` has passed, if any, in
/// the order the evaluator itself checks them. These are the comparisons of
/// its `check_heap_size_limit` and `check_tick_count_limit`, whose result
/// type `starlark` doesn't export.
pub fn budget_failure(eval: &Evaluator<'_, '_, '_>, budget: Budget) -> Option<PluginFailure> {
    let heap = eval.heap().peak_allocated_bytes() + eval.frozen_heap().allocated_bytes();
    if heap > budget.heap_bytes {
        Some(PluginFailure::HeapBudget(budget.heap_bytes))
    } else if eval.get_total_tick_count() > budget.ticks {
        Some(PluginFailure::StepBudget(budget.ticks))
    } else {
        None
    }
}

/// Evaluates `ast` in `module` under the default budget, as every step of
/// loading a plugin or rule file does.
pub(crate) fn evaluate_in(module: &Module<'_>, ast: AstModule) -> Result<(), LoadError> {
    let mut eval = Evaluator::new(module);
    let budget = Budget::default();
    limit(&mut eval, budget).map_err(|e| LoadError::Starlark(e.to_string()))?;
    match eval.eval_module(ast, globals()) {
        Ok(_) => Ok(()),
        Err(_) if budget_failure(&eval, budget).is_some() => Err(LoadError::Budget),
        Err(e) => Err(LoadError::Starlark(e.to_string())),
    }
}

fn prelude() -> Result<&'static FrozenModule, LoadError> {
    static LOADED: OnceLock<Result<FrozenModule, String>> = OnceLock::new();
    LOADED
        .get_or_init(|| load_prelude().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| LoadError::Starlark(e.clone()))
}

fn load_prelude() -> Result<FrozenModule, LoadError> {
    let ast = AstModule::parse("prelude.star", PRELUDE.to_owned(), &dialect())
        .map_err(|e| LoadError::Starlark(e.to_string()))?;
    Module::with_temp_heap(|module| {
        evaluate_in(&module, ast)?;
        module
            .freeze()
            .map_err(|e| LoadError::Starlark(format!("{e:?}")))
    })
}

/// Evaluates `ast` after the prelude and freezes the module it defines.
fn evaluate(ast: AstModule, prelude: &FrozenModule) -> Result<FrozenModule, LoadError> {
    Module::with_temp_heap(|module| {
        module.import_public_symbols(prelude);
        evaluate_in(&module, ast)?;
        module
            .freeze()
            .map_err(|e| LoadError::Starlark(format!("{e:?}")))
    })
}

/// The `members` field of the frozen `plugin(...)` struct.
fn members_field(plugin: FrozenValue) -> Result<FrozenValue, LoadError> {
    let fields = FrozenStructRef::from_value(plugin)
        .ok_or_else(|| LoadError::NoPlugin("`PLUGIN` isn't a struct".into()))?;
    let members = fields
        .iter()
        .find(|(name, _)| name.as_str() == "members")
        .map(|(_, value)| value)
        .ok_or_else(|| LoadError::NoPlugin("`members` is missing".into()))?;
    if members.to_value().get_type() != "function" {
        return Err(LoadError::NoPlugin("`members` isn't a function".into()));
    }
    Ok(members)
}

impl Extension {
    /// Loads an extension from its manifest's text and its entry file's,
    /// refusing an invalid or incompatible manifest before any Starlark
    /// runs (REQ-1456).
    pub fn from_files(manifest: &str, entry: &str) -> Result<Extension, LoadError> {
        Extension::load(Manifest::parse(manifest)?, entry)
    }

    /// Loads the entry file `source` of the extension `manifest` describes,
    /// under the default [`Budget`].
    pub fn load(manifest: Manifest, source: &str) -> Result<Extension, LoadError> {
        // The loaded plugin reads its own table without asking each time
        // whether the manifest has one.
        let plugin_manifest = manifest.plugin.clone().ok_or(LoadError::NotPlugin)?;
        let ast = parse(&plugin_manifest.entry, source)?;
        let prelude = prelude()?;
        let frozen = evaluate(ast, prelude)?;
        let plugin = frozen
            .get("PLUGIN")
            .map_err(|e| LoadError::NoPlugin(e.to_string()))?;
        let convert::Registration {
            annotations,
            local_types,
            helpers,
            stripped_elements,
            sneaky_throws_annotations,
        } = convert::registration(plugin.value()).map_err(LoadError::NoPlugin)?;
        // `members` lives in the frozen heap `plugin` owns.
        let members = plugin.try_map(members_field)?;
        Ok(Extension {
            manifest,
            plugin: plugin_manifest,
            annotations,
            local_types,
            helpers,
            stripped_elements,
            sneaky_throws_annotations,
            members,
        })
    }

    /// The extension's id, as `[extensions]` names it.
    pub fn name(&self) -> &str {
        &self.manifest.id
    }

    /// The extension's validated manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The binary name of the processor the plugin stands in for, or
    /// `None` for one that runs on every Java file.
    pub fn processor(&self) -> Option<&str> {
        self.plugin.processor()
    }

    /// The qualified annotation names that make a class a candidate.
    pub fn annotations(&self) -> &[SmolStr] {
        &self.annotations
    }

    /// The types whose locals take their initializer's type, by qualified
    /// name (ADR-0687).
    pub fn local_types(&self) -> &[(SmolStr, LocalKind)] {
        &self.local_types
    }

    /// The annotations that make a local class a helper, whose methods the
    /// rest of its block calls unqualified, by qualified name (ADR-0688).
    pub fn helpers(&self) -> &[SmolStr] {
        &self.helpers
    }

    /// The element names the processor takes out of its annotations before
    /// javac reads them, such as Lombok's `onMethod_` (ADR-0688).
    pub fn stripped_elements(&self) -> &[SmolStr] {
        &self.stripped_elements
    }

    /// The annotations that exempt a method's body from reporting the
    /// checked exceptions their class literals name, or every one when they
    /// name none, by qualified name: Lombok's `@SneakyThrows` (API 1.5). The
    /// plugin's `sneaky_throws` fact says the same of a named class's
    /// methods; this list reaches the methods of anonymous and local
    /// classes, which no plugin reads (ADR-0687).
    pub fn sneaky_throws_annotations(&self) -> &[SmolStr] {
        &self.sneaky_throws_annotations
    }

    /// The configuration files the plugin reads, by file name.
    pub fn config_files(&self) -> &[SmolStr] {
        &self.plugin.config
    }

    /// The keyword a configuration file's import line starts with, or `None`
    /// when the plugin's files import nothing (ADR-0688).
    pub fn config_import(&self) -> Option<&SmolStr> {
        self.plugin.config_import.as_ref()
    }

    /// Whether `class` is a candidate for this plugin: it mentions one of
    /// the plugin's annotations, or a configuration file applies to it.
    pub fn applies_to(&self, class: &ClassDecl) -> bool {
        class.mentions_any(&self.annotations) || !class.config.is_empty()
    }

    /// What the plugin gives `class`, under the default budget.
    #[cfg(test)]
    pub(crate) fn members(&self, class: &ClassDecl) -> Result<PluginOutput, PluginFailure> {
        match self.members_within(class, Budget::default(), || false) {
            Ok(output) => Ok(output),
            Err(CallError::Failed(failure)) => Err(failure),
            Err(CallError::Cancelled) => panic!("nothing cancels this call"),
        }
    }

    /// What the plugin gives `class`, stopping it at `budget`, or when
    /// `cancelled` answers `true`. The host checks `cancelled` before
    /// starting, and the evaluator asks it every thousand ticks and when
    /// the call ends, from inside the plugin's frames, so it must return
    /// rather than unwind.
    ///
    /// # Errors
    ///
    /// [`CallError::Cancelled`] when `cancelled` answered `true`, whatever
    /// else the call did. [`CallError::Failed`] when the plugin raised an
    /// error, passed `budget`, or returned something invalid.
    pub fn members_within(
        &self,
        class: &ClassDecl,
        budget: Budget,
        cancelled: impl Fn() -> bool,
    ) -> Result<PluginOutput, CallError> {
        if cancelled() {
            return Err(CallError::Cancelled);
        }
        let stopped_by_caller = Cell::new(false);
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            limit(&mut eval, budget)?;
            eval.set_check_cancelled(Box::new(|| {
                let stop = cancelled();
                if stop {
                    stopped_by_caller.set(true);
                }
                stop
            }));
            let cls: Value<'_> = values::class_value(module.heap(), class);
            let function = module.heap().access_owned_frozen_value(&self.members);
            let result = eval.eval_function(function, &[cls], &[]);
            if stopped_by_caller.get() {
                return Err(CallError::Cancelled);
            }
            let failure = match result {
                Ok(value) => {
                    return convert::output(value).map_err(|e| PluginFailure::Invalid(e).into());
                }
                Err(e) => budget_failure(&eval, budget)
                    .unwrap_or_else(|| PluginFailure::Error(e.to_string())),
            };
            Err(failure.into())
        })
    }
}

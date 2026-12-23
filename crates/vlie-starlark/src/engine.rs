// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Loading a processor plugin and calling it under a budget (ADR-0686).

use std::cell::Cell;
use std::rc::Rc;

use smol_str::SmolStr;
use starlark::codemap::FileSpanRef;
use starlark::environment::{FrozenModule, Globals, LibraryExtension, Module};
use starlark::eval::{BeforeStmtFunc, BeforeStmtFuncDyn, Evaluator};
use starlark::syntax::{AstModule, Dialect};
use starlark::values::structs::FrozenStructRef;
use starlark::values::{FrozenValue, OwnedFrozenValue, Value};

use crate::api::{ClassDecl, LocalKind, PluginOutput};
use crate::convert;
use crate::manifest::{MAX_SOURCE_BYTES, Manifest, ManifestError};

/// The constructors every plugin sees.
const PRELUDE: &str = include_str!("prelude.star");

/// The deepest call stack a plugin may build, which bounds recursion.
const MAX_CALL_STACK: usize = 200;

/// The most tokens one expression may chain, summed over the brackets it
/// sits in. The parser and the compiler recurse on an expression's shape, so
/// an unbounded chain (`1 + 1 + ...`, `[[[...]]]`) overflows the native stack
/// and aborts the process, which no budget or `catch_unwind` contains.
pub const MAX_EXPRESSION_DEPTH: usize = 500;

/// Whether `source` holds an expression deeper than `limit`: the tokens since
/// the last separator (`,`, `:`, `;`, or a line end outside brackets) at each
/// open bracket level, summed. Strings and comments count as one token or
/// none.
fn expression_deeper_than(source: &str, limit: usize) -> bool {
    let bytes = source.as_bytes();
    let (mut stack, mut run, mut outer, mut i) = (Vec::<usize>::new(), 0usize, 0usize, 0usize);
    while i < bytes.len() {
        let byte = bytes[i];
        match byte {
            b'#' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            quote @ (b'"' | b'\'') => {
                let triple = bytes[i..].starts_with(&[quote; 3]);
                i += if triple { 3 } else { 1 };
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if triple && bytes[i..].starts_with(&[quote; 3]) {
                        i += 3;
                        break;
                    }
                    if !triple && (bytes[i] == quote || bytes[i] == b'\n') {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                run += 1;
            }
            b'(' | b'[' | b'{' => {
                stack.push(run + 1);
                outer += run + 1;
                run = 0;
                i += 1;
            }
            b')' | b']' | b'}' => {
                if let Some(opened) = stack.pop() {
                    outer -= opened;
                    run = opened;
                }
                i += 1;
            }
            b',' | b';' | b':' => {
                run = 0;
                i += 1;
            }
            b'\n' => {
                if stack.is_empty() {
                    run = 0;
                }
                i += 1;
            }
            b' ' | b'\t' | b'\r' => i += 1,
            c if c.is_ascii_alphanumeric() || c == b'_' => {
                run += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
            }
            _ => {
                run += 1;
                i += 1;
            }
        }
        if outer + run > limit {
            return true;
        }
    }
    false
}

/// How much a plugin may do in one call: statements run and bytes its heap
/// holds, both counted before each statement, so the same input stops at the
/// same point on every machine (ADR-1400).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Budget {
    pub statements: u64,
    pub heap_bytes: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Budget {
            statements: 1_000_000,
            heap_bytes: 10 * 1024 * 1024,
        }
    }
}

/// Why a `.star` file couldn't be loaded as a plugin.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("{0}")]
    Starlark(String),
    #[error("the file assigns no `PLUGIN`, or `PLUGIN` isn't a `plugin(...)` value: {0}")]
    NoPlugin(String),
    #[error("the file ran past its budget while loading")]
    Budget,
    #[error("{0}")]
    Manifest(#[from] ManifestError),
    #[error("the entry file is larger than {MAX_SOURCE_BYTES} bytes")]
    TooLarge,
    #[error("the entry file holds an expression more than {MAX_EXPRESSION_DEPTH} tokens deep")]
    TooDeep,
}

/// Why a plugin gave a class nothing (REQ-1448).
#[derive(Clone, Debug, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PluginFailure {
    #[error("it raised an error: {0}")]
    Error(String),
    #[error("it ran more than {0} statements")]
    StepBudget(u64),
    #[error("its heap grew past {0} bytes")]
    HeapBudget(usize),
    #[error("it returned an invalid member: {0}")]
    Invalid(String),
}

/// A loaded processor plugin.
pub struct Extension {
    manifest: Manifest,
    annotations: Vec<SmolStr>,
    local_types: Vec<(SmolStr, LocalKind)>,
    helpers: Vec<SmolStr>,
    stripped_elements: Vec<SmolStr>,
    sneaky_throws_annotations: Vec<SmolStr>,
    members: OwnedFrozenValue,
    // Keeps the heap `members` lives in.
    _module: FrozenModule,
}

impl std::fmt::Debug for Extension {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Extension")
            .field("manifest", &self.manifest)
            .field("annotations", &self.annotations)
            .finish_non_exhaustive()
    }
}

fn globals() -> Globals {
    Globals::extended_by(&[LibraryExtension::StructType])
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

    let prelude = load_prelude()?;
    let globals = globals();
    let mut symbols: Vec<ExposedSymbol> = globals
        .documentation()
        .members
        .into_iter()
        .chain(prelude.documentation().members)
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
    // A name the documentation leaves out is still a name plugin code can
    // use, so it is listed too, with nothing known about it.
    let undocumented: Vec<String> = globals
        .names()
        .chain(prelude.names())
        .map(|name| name.as_str().to_owned())
        .filter(|name| !symbols.iter().any(|symbol| symbol.name == *name))
        .collect();
    symbols.extend(undocumented.into_iter().map(|name| ExposedSymbol {
        name,
        parameters: Vec::new(),
        members: Vec::new(),
    }));
    symbols.sort_by(|a, b| a.name.cmp(&b.name));
    symbols.dedup_by(|a, b| a.name == b.name);
    Ok(symbols)
}

fn dialect() -> Dialect {
    Dialect {
        enable_load: false,
        ..Dialect::Standard
    }
}

/// What stopped a metered evaluation.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Exceeded {
    Steps,
    Heap,
}

/// The statement hook that enforces a [`Budget`].
struct Meter {
    left: u64,
    heap_bytes: usize,
    exceeded: Rc<Cell<Option<Exceeded>>>,
}

#[derive(Debug, thiserror::Error)]
#[error("the plugin ran past its budget")]
struct BudgetExceeded;

impl<'e> BeforeStmtFuncDyn<'e> for Meter {
    fn call<'v>(
        &mut self,
        _span: FileSpanRef,
        _continued: bool,
        eval: &mut Evaluator<'v, '_, 'e>,
    ) -> starlark::Result<()> {
        if self.left == 0 {
            self.exceeded.set(Some(Exceeded::Steps));
            return Err(starlark::Error::new_other(BudgetExceeded));
        }
        self.left -= 1;
        if eval.heap().allocated_bytes() > self.heap_bytes {
            self.exceeded.set(Some(Exceeded::Heap));
            return Err(starlark::Error::new_other(BudgetExceeded));
        }
        Ok(())
    }
}

/// Whether `error` is the evaluator's own heap or tick limit, which it
/// raises inside expressions such as comprehensions, where no statement
/// runs. `starlark` is pinned to one version, and a test pins the messages.
fn evaluator_limit(error: &starlark::Error) -> Option<Exceeded> {
    let text = error.without_diagnostic().to_string();
    if text.contains("Heap memory limit of") {
        Some(Exceeded::Heap)
    } else if text.contains("Execution duration limit of") {
        Some(Exceeded::Steps)
    } else {
        None
    }
}

/// Puts `budget`'s meter on `eval` and returns the cell it reports into.
/// The evaluator's own heap and tick limits cover what runs between
/// statements: a comprehension allocates and loops without one.
fn meter(
    eval: &mut Evaluator<'_, '_, '_>,
    budget: Budget,
) -> Result<Rc<Cell<Option<Exceeded>>>, String> {
    eval.set_max_callstack_size(MAX_CALL_STACK)
        .map_err(|e| e.to_string())?;
    eval.set_max_heap_size(budget.heap_bytes.max(1))
        .map_err(|e| e.to_string())?;
    eval.set_max_tick_count(budget.statements.max(1))
        .map_err(|e| e.to_string())?;
    let exceeded = Rc::new(Cell::new(None));
    eval.before_stmt_for_dap(BeforeStmtFunc::from_dyn(Box::new(Meter {
        left: budget.statements,
        heap_bytes: budget.heap_bytes,
        exceeded: exceeded.clone(),
    })));
    Ok(exceeded)
}

fn load_prelude() -> Result<FrozenModule, LoadError> {
    let ast = AstModule::parse("prelude.star", PRELUDE.to_owned(), &dialect())
        .map_err(|e| LoadError::Starlark(e.to_string()))?;
    Module::with_temp_heap(|module| {
        {
            let mut eval = Evaluator::new(&module);
            eval.eval_module(ast, &globals())
                .map_err(|e| LoadError::Starlark(e.to_string()))?;
        }
        module
            .freeze()
            .map_err(|e| LoadError::Starlark(format!("{e:?}")))
    })
}

/// Evaluates `ast` after the prelude, under the default budget, and freezes
/// the module it defines.
fn evaluate(ast: AstModule, prelude: &FrozenModule) -> Result<FrozenModule, LoadError> {
    Module::with_temp_heap(|module| {
        module.import_public_symbols(prelude);
        {
            let mut eval = Evaluator::new(&module);
            let exceeded = meter(&mut eval, Budget::default()).map_err(LoadError::Starlark)?;
            if let Err(e) = eval.eval_module(ast, &globals()) {
                if exceeded.get().is_some() || evaluator_limit(&e).is_some() {
                    return Err(LoadError::Budget);
                }
                return Err(LoadError::Starlark(e.to_string()));
            }
        }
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
        if source.len() > MAX_SOURCE_BYTES {
            return Err(LoadError::TooLarge);
        }
        if expression_deeper_than(source, MAX_EXPRESSION_DEPTH) {
            return Err(LoadError::TooDeep);
        }
        let prelude = load_prelude()?;
        let ast = AstModule::parse(&manifest.entry, source.to_owned(), &dialect())
            .map_err(|e| LoadError::Starlark(e.to_string()))?;
        let frozen = evaluate(ast, &prelude)?;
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
            annotations,
            local_types,
            helpers,
            stripped_elements,
            sneaky_throws_annotations,
            members,
            _module: frozen,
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
        self.manifest.processor()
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
        &self.manifest.config
    }

    /// Whether `class` is a candidate for this plugin: it mentions one of
    /// the plugin's annotations, or a configuration file applies to it.
    pub fn applies_to(&self, class: &ClassDecl) -> bool {
        class.mentions_any(&self.annotations) || !class.config.is_empty()
    }

    /// What the plugin gives `class`, under the default budget.
    pub fn members(&self, class: &ClassDecl) -> Result<PluginOutput, PluginFailure> {
        self.members_within(class, Budget::default())
    }

    /// What the plugin gives `class`, stopping it at `budget`.
    pub fn members_within(
        &self,
        class: &ClassDecl,
        budget: Budget,
    ) -> Result<PluginOutput, PluginFailure> {
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            let exceeded = meter(&mut eval, budget).map_err(PluginFailure::Error)?;
            let cls: Value<'_> = convert::class_value(module.heap(), class);
            // SAFETY: `self` owns the frozen heap `members` lives in, through
            // `self.members`' owner and `self._module`, and outlives this call,
            // so the value stays valid for every use the evaluation makes.
            let function = unsafe { self.members.unchecked_frozen_value() }.to_value();
            let result = eval.eval_function(function, &[cls], &[]);
            // The evaluator checks its limits every thousand ticks, so a
            // call that ends between two checks is measured once more here.
            let ended_over = eval.heap().peak_allocated_bytes() > budget.heap_bytes;
            let stopped = exceeded
                .get()
                .or_else(|| result.as_ref().err().and_then(evaluator_limit))
                .or(ended_over.then_some(Exceeded::Heap));
            match (result, stopped) {
                (_, Some(Exceeded::Steps)) => Err(PluginFailure::StepBudget(budget.statements)),
                (_, Some(Exceeded::Heap)) => Err(PluginFailure::HeapBudget(budget.heap_bytes)),
                (Err(e), None) => Err(PluginFailure::Error(e.to_string())),
                (Ok(value), None) => convert::output(value).map_err(PluginFailure::Invalid),
            }
        })
    }
}

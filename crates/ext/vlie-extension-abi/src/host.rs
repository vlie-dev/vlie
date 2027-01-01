// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::sync::Arc;

use smol_str::SmolStr;

use crate::{ClassDecl, LocalKind, PluginOutput};

/// Structural identity and declaration-stage options of one loaded extension.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExtensionInfo {
    /// Manifest id, unique within a host.
    pub id: SmolStr,
    /// Hash of the executable content and any manifest text the runtime hashes.
    /// A WebAssembly pack uses the pinned SHA-256 digest of its binary.
    pub content_hash: [u8; 32],
    /// Qualified names the extension may reference, sorted and deduplicated.
    /// The declaration dependency graph treats their type prefixes as implicit dependencies.
    pub referenced_names: Vec<SmolStr>,
    /// Processor binary name; absent for always-enabled plugins.
    pub processor: Option<SmolStr>,
    /// Annotations that make a class a candidate.
    pub annotations: Vec<SmolStr>,
    /// Local types inferred from their initializer.
    pub local_types: Vec<(SmolStr, LocalKind)>,
    /// Annotations that mark local helper classes.
    pub helpers: Vec<SmolStr>,
    /// Elements removed from processor annotations.
    pub stripped_elements: Vec<SmolStr>,
    /// Annotations exempting methods from checked-exception checks.
    pub sneaky_throws_annotations: Vec<SmolStr>,
    /// Configuration file names read by this plugin.
    pub config_files: Vec<SmolStr>,
    /// Keyword identifying configuration imports.
    pub config_import: Option<SmolStr>,
}

/// Extract possible qualified names from extension or configuration text.
/// A candidate can include member and nested type suffixes.
pub fn qualified_name_candidates(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '.')))
        .map(|word| word.trim_matches('.'))
        .filter(|word| word.contains('.'))
}

/// The ordered loaded extension identities and project activation overrides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveExtensions {
    /// The host's descriptors, in application order.
    pub extensions: Arc<[ExtensionInfo]>,
    /// Explicitly enabled ids.
    pub enable: BTreeSet<SmolStr>,
    /// Explicitly disabled ids, taking precedence over enable.
    pub disable: BTreeSet<SmolStr>,
}

/// Why a declaration-stage plugin gave a class no output (REQ-1448).
#[derive(Clone, Debug, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PluginFailure {
    /// No extension with this id is installed on the host.
    #[error("extension {0} is not loaded")]
    NotLoaded(SmolStr),
    /// The runtime raised an error or trapped.
    #[error("it raised an error: {0}")]
    Error(String),
    /// The plugin exceeded its execution step budget.
    #[error("it ran more than {0} ticks")]
    StepBudget(u64),
    /// The plugin exceeded its memory budget in bytes.
    #[error("its heap grew past {0} bytes")]
    HeapBudget(usize),
    /// The runtime rejected the plugin's output.
    #[error("it returned invalid output: {0}")]
    Invalid(String),
}

/// Why a plugin call returned no output.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    /// The caller cancelled the call; this is never a plugin failure.
    #[error("the plugin call was cancelled")]
    Cancelled,
    /// The runtime failed to produce valid output.
    #[error(transparent)]
    Failed(#[from] PluginFailure),
}

/// Runtime-independent declaration-stage evaluation. A host's descriptors and
/// executable content are immutable for its lifetime. Calls are deterministic
/// for the same identity and class view. The host polls cancellation during
/// evaluation and returns after dropping the evaluator.
pub trait ExtensionHost: Send + Sync {
    /// The extensions available to the database, in application order.
    fn extensions(&self) -> &[ExtensionInfo];

    /// Evaluate one loaded extension on a raw class declaration.
    /// The cancellation probe returns normally and signals when to stop.
    /// Cancellation takes precedence over [`PluginFailure::NotLoaded`].
    ///
    /// # Errors
    ///
    /// Returns [`CallError::Cancelled`] when the probe signals cancellation,
    /// or [`CallError::Failed`] if the id is absent, evaluation fails or
    /// exceeds a budget, or the plugin returns invalid output.
    fn evaluate(
        &self,
        id: &str,
        class: &ClassDecl,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PluginOutput, CallError>;
}

/// Host for databases that do not load extensions.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct NoExtensions;

impl ExtensionHost for NoExtensions {
    fn extensions(&self) -> &[ExtensionInfo] {
        &[]
    }

    fn evaluate(
        &self,
        id: &str,
        _class: &ClassDecl,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PluginOutput, CallError> {
        if cancelled() {
            return Err(CallError::Cancelled);
        }
        Err(PluginFailure::NotLoaded(id.into()).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Access, ClassKind, Modality};

    fn empty_class() -> ClassDecl {
        ClassDecl {
            name: "C".into(),
            kind: ClassKind::Class,
            access: Access::Public,
            modality: Modality::Open,
            modifiers: Vec::new(),
            annotations: Vec::new(),
            type_params: Vec::new(),
            fields: Vec::new(),
            properties: Vec::new(),
            record_components: Vec::new(),
            constructors: Vec::new(),
            methods: Vec::new(),
            nested: Vec::new(),
            enclosing: Vec::new(),
            package: SmolStr::default(),
            imports: Vec::new(),
            superclass: None,
            interfaces: Vec::new(),
            config: Vec::new(),
        }
    }

    #[test]
    fn no_extensions_checks_cancellation_before_not_loaded() {
        let host = NoExtensions;
        assert!(host.extensions().is_empty());
        let cls = empty_class();
        assert_eq!(
            host.evaluate("lombok", &cls, &|| true),
            Err(CallError::Cancelled)
        );
        assert_eq!(
            host.evaluate("lombok", &cls, &|| false),
            Err(CallError::Failed(PluginFailure::NotLoaded("lombok".into())))
        );
    }

    #[test]
    fn qualified_name_candidates_extracts_dotted_tokens() {
        let found: Vec<&str> = qualified_name_candidates("").collect();
        assert!(found.is_empty());
        let found: Vec<&str> = qualified_name_candidates("... .foo. bar").collect();
        assert!(found.is_empty());
        let found: Vec<&str> =
            qualified_name_candidates("lombok.Getter, com.acme.Outer$Inner.f();").collect();
        assert_eq!(found, ["lombok.Getter", "com.acme.Outer$Inner.f"]);
    }
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_extension_abi::{
    CallError, ClassDecl, ExtensionHost, ExtensionInfo, PluginFailure, PluginOutput,
    qualified_name_candidates,
};

use crate::{BUNDLED, Budget, Extension, LoadError, Manifest};

/// Where a discovered extension came from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExtensionOrigin {
    /// Compiled into the binary.
    Bundled,
    /// The directory holding the project's extension.
    Project(std::path::PathBuf),
}

/// Source text read by the workspace before loading an extension.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExtensionSource {
    /// Location from which the workspace discovered this extension.
    pub origin: ExtensionOrigin,
    /// The extension manifest's UTF-8 text.
    pub manifest: Arc<str>,
    /// The manifest's entry file as UTF-8 text.
    pub entry: Arc<str>,
}

/// Immutable collection of compiled Starlark extensions and their descriptors.
#[derive(Default)]
pub struct StarlarkHost {
    extensions: Vec<Extension>,
    info: Vec<ExtensionInfo>,
}

impl StarlarkHost {
    /// Compile each extension and retain its identity with the evaluator.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] if any manifest or entry is invalid, an id is
    /// duplicated, or loading exceeds a limit or fails during evaluation.
    pub fn from_sources(sources: &[ExtensionSource]) -> Result<Self, LoadError> {
        let mut host = Self::default();
        for source in sources {
            host.load_source(source)?;
        }
        Ok(host)
    }

    /// Compile and add one source to the host before publishing it.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] if the manifest or entry is invalid, the id is
    /// already loaded, or loading exceeds a limit or fails during evaluation.
    /// A failed load leaves the installed extensions unchanged.
    pub fn load_source(&mut self, source: &ExtensionSource) -> Result<(), LoadError> {
        let manifest = Manifest::parse(&source.manifest)?;
        if self.info.iter().any(|info| info.id == manifest.id) {
            return Err(LoadError::DuplicateId(manifest.id));
        }
        let extension = Extension::load(manifest, &source.entry)?;
        let mut hash = blake3::Hasher::new();
        hash.update(&(source.manifest.len() as u64).to_le_bytes());
        hash.update(source.manifest.as_bytes());
        hash.update(source.entry.as_bytes());
        let mut referenced_names: Vec<SmolStr> = qualified_name_candidates(&source.manifest)
            .chain(qualified_name_candidates(&source.entry))
            .map(SmolStr::new)
            .collect();
        referenced_names.sort_unstable();
        referenced_names.dedup();
        self.info.push(ExtensionInfo {
            id: extension.name().into(),
            content_hash: *hash.finalize().as_bytes(),
            referenced_names,
            processor: extension.processor().map(Into::into),
            annotations: extension.annotations().to_vec(),
            local_types: extension.local_types().to_vec(),
            helpers: extension.helpers().to_vec(),
            stripped_elements: extension.stripped_elements().to_vec(),
            sneaky_throws_annotations: extension.sneaky_throws_annotations().to_vec(),
            config_files: extension.config_files().to_vec(),
            config_import: extension.config_import().cloned(),
        });
        self.extensions.push(extension);
        Ok(())
    }

    /// The bundled extension sources, in application order.
    pub fn bundled_sources() -> Vec<ExtensionSource> {
        BUNDLED
            .iter()
            .map(|source| ExtensionSource {
                origin: ExtensionOrigin::Bundled,
                manifest: source.manifest.into(),
                entry: source.entry.into(),
            })
            .collect()
    }
}

impl ExtensionHost for StarlarkHost {
    fn extensions(&self) -> &[ExtensionInfo] {
        &self.info
    }

    fn evaluate(
        &self,
        id: &str,
        class: &ClassDecl,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PluginOutput, CallError> {
        if cancelled() {
            return Err(CallError::Cancelled);
        }
        let extension = self
            .extensions
            .iter()
            .find(|extension| extension.name() == id)
            .ok_or_else(|| PluginFailure::NotLoaded(id.into()))?;
        extension.members_within(class, Budget::default(), cancelled)
    }
}

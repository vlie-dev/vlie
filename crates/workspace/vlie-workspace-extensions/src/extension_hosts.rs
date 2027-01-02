// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use vlie_extension_abi::{
    CallError, ClassDecl, ExtensionHost, ExtensionInfo, PluginFailure, PluginOutput,
};
use vlie_extension_starlark::StarlarkHost;
use vlie_extension_wasm::{PackSource, WasmHost};

use crate::RefusedExtension;

/// The runtime hosts installed together on a workspace database.
pub struct ExtensionHosts<S = StarlarkHost> {
    starlark: S,
    wasm: WasmHost,
    info: Vec<ExtensionInfo>,
}

impl<S: ExtensionHost> ExtensionHosts<S> {
    /// Combine a declaration extension host with a WebAssembly host whose
    /// compiled-pack cache lives under `wasm_cache_dir`.
    pub fn with_wasm_cache_dir(starlark: S, wasm_cache_dir: PathBuf) -> Self {
        // The database's descriptor list owns its structural identities.
        let info = starlark.extensions().to_vec();
        Self {
            starlark,
            wasm: WasmHost::with_cache_dir(wasm_cache_dir),
            info,
        }
    }

    /// Append a validated pack or produce a workspace load refusal.
    pub(crate) fn admit_pack(&mut self, pack: PackSource<'_>) -> Result<(), RefusedExtension> {
        let location = pack.info.id.to_string();
        if self.info.iter().any(|info| info.id == pack.info.id) {
            return Err(RefusedExtension {
                location,
                reason: "another extension has the same id".into(),
            });
        }
        let previous_count = self.wasm.extensions().len();
        self.wasm.load(pack).map_err(|error| RefusedExtension {
            location,
            reason: error.to_string(),
        })?;
        // Publish the admitted pack's structural identity in the same order as
        // the immutable runtime hosts evaluate their extensions.
        self.info
            .extend_from_slice(&self.wasm.extensions()[previous_count..]);
        Ok(())
    }
}

impl From<StarlarkHost> for ExtensionHosts {
    fn from(starlark: StarlarkHost) -> Self {
        match vlie_core::configured_user_cache_dir() {
            Some(dir) => Self::with_wasm_cache_dir(starlark, dir.join("wasm")),
            None => {
                let info = starlark.extensions().to_vec();
                Self {
                    starlark,
                    wasm: WasmHost::default(),
                    info,
                }
            }
        }
    }
}

impl<S: ExtensionHost> ExtensionHost for ExtensionHosts<S> {
    fn extensions(&self) -> &[ExtensionInfo] {
        &self.info
    }

    fn evaluate(
        &self,
        id: &str,
        class: &ClassDecl,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PluginOutput, CallError> {
        if self.starlark.extensions().iter().any(|info| info.id == id) {
            self.starlark.evaluate(id, class, cancelled)
        } else if self.wasm.extensions().iter().any(|info| info.id == id) {
            self.wasm.evaluate(id, class, cancelled)
        } else if cancelled() {
            Err(CallError::Cancelled)
        } else {
            Err(PluginFailure::NotLoaded(id.into()).into())
        }
    }
}

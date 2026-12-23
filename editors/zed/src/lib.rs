// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Zed extension that starts `vlie lsp` for Java and Kotlin.
//!
//! It is a thin client: it finds the server binary, forwards the user's
//! `lsp.vlie` settings, and holds no analysis of its own.

mod release;

use std::fs;

use release::{Arch, Os};
use zed_extension_api::{
    self as zed, Command, DownloadedFileType, LanguageServerId, LanguageServerInstallationStatus,
    Result, Worktree, serde_json::Value, settings::LspSettings,
};

/// The extension's version, which is also the exact server release it runs.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The name `extension.toml` gives the language server, which keys the user's
/// `lsp.vlie` settings.
const SERVER_NAME: &str = "vlie";

struct VlieExtension;

impl VlieExtension {
    /// The path of the `v<version>` release binary, downloading it when it is
    /// not cached. `Err` carries why the step was skipped.
    fn release_binary(&self, id: &LanguageServerId) -> Result<String> {
        let (os, arch) = zed::current_platform();
        let platform = release::platform_name(os.into(), arch.into())?;
        let binary = release::binary_path(VERSION, platform);
        if fs::metadata(&binary).is_ok_and(|metadata| metadata.is_file()) {
            return Ok(binary);
        }

        zed::set_language_server_installation_status(
            id,
            &LanguageServerInstallationStatus::Downloading,
        );
        let file_type = if release::is_zip(platform) {
            DownloadedFileType::Zip
        } else {
            DownloadedFileType::GzipTar
        };
        // Zed refuses the download unless the user granted `download_file`.
        // That refusal and a network failure end this step alike, and the
        // lookup goes on to `PATH`.
        let downloaded = zed::download_file(
            &release::archive_url(VERSION, platform),
            &release::install_dir(VERSION, platform),
            file_type,
        )
        .and_then(|()| zed::make_file_executable(&binary));
        zed::set_language_server_installation_status(id, &LanguageServerInstallationStatus::None);
        downloaded.map(|()| binary)
    }
}

/// The server's command from the three places of the binary resolution order:
/// the configured path, the exact-version release, then `PATH`.
fn resolve_binary(
    extension: &VlieExtension,
    id: &LanguageServerId,
    configured: Option<&str>,
    worktree: &Worktree,
) -> Result<String> {
    if let Some(path) = configured {
        return Ok(path.to_string());
    }
    let skipped = match extension.release_binary(id) {
        Ok(path) => return Ok(path),
        Err(reason) => reason,
    };
    worktree.which("vlie").ok_or_else(|| {
        format!(
            "Vlie's server was not found. Searched the `lsp.vlie.binary.path` setting (unset), \
             the v{VERSION} release ({skipped}) and `vlie` on PATH. Install it from \
             https://github.com/{}/releases/tag/v{VERSION}.",
            release::REPOSITORY
        )
    })
}

impl zed::Extension for VlieExtension {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Command> {
        let binary = LspSettings::for_worktree(SERVER_NAME, worktree)
            .ok()
            .and_then(|settings| settings.binary);
        let configured = binary.as_ref().and_then(|binary| binary.path.as_deref());
        let command = resolve_binary(self, id, configured, worktree)?;

        let args = binary
            .as_ref()
            .and_then(|binary| binary.arguments.clone())
            .unwrap_or_else(|| vec!["lsp".to_string()]);
        let mut env = worktree.shell_env();
        if let Some(overrides) = binary.and_then(|binary| binary.env) {
            env.extend(overrides);
        }
        Ok(Command { command, args, env })
    }

    fn language_server_initialization_options(
        &mut self,
        _id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Option<Value>> {
        // `lsp.vlie.initialization_options` passes through as is, so a user
        // sets `telemetry` and `trusted` there.
        Ok(LspSettings::for_worktree(SERVER_NAME, worktree)
            .ok()
            .and_then(|settings| settings.initialization_options))
    }

    fn language_server_workspace_configuration(
        &mut self,
        _id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Option<Value>> {
        // `lsp.vlie.settings` holds the `vlie` section the server asks for in
        // `workspace/configuration`, as `{ "vlie": { "sync": "automatic" } }`.
        Ok(LspSettings::for_worktree(SERVER_NAME, worktree)
            .ok()
            .and_then(|settings| settings.settings))
    }
}

impl From<zed::Os> for Os {
    fn from(os: zed::Os) -> Self {
        match os {
            zed::Os::Mac => Self::Mac,
            zed::Os::Linux => Self::Linux,
            zed::Os::Windows => Self::Windows,
        }
    }
}

impl From<zed::Architecture> for Arch {
    fn from(arch: zed::Architecture) -> Self {
        match arch {
            zed::Architecture::Aarch64 => Self::Aarch64,
            zed::Architecture::X8664 => Self::X8664,
            zed::Architecture::X86 => Self::X86,
        }
    }
}

zed::register_extension!(VlieExtension);

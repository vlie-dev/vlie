// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Zed extension that starts `vlie lsp` for Java and Kotlin.
//!
//! It is a thin client: it finds the server binary, forwards the user's
//! `lsp.vlie` settings, and holds no analysis of its own.

mod release;
mod resolve;
mod settings;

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

/// Zed and the extension's working directory, as the resolver sees them.
struct ZedHost<'a> {
    id: &'a LanguageServerId,
    worktree: &'a Worktree,
}

impl resolve::Host for ZedHost<'_> {
    fn is_file(&self, path: &str) -> bool {
        fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
    }

    fn download(&mut self, url: &str, dir: &str, zip: bool) -> Result<(), String> {
        let file_type = if zip {
            DownloadedFileType::Zip
        } else {
            DownloadedFileType::GzipTar
        };
        zed::download_file(url, dir, file_type)
    }

    fn make_executable(&mut self, path: &str) -> Result<(), String> {
        zed::make_file_executable(path)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        fs::rename(from, to).map_err(|error| format!("moving {from} to {to}: {error}"))
    }

    fn remove_dir_all(&mut self, path: &str) {
        // A missing directory is the usual case, and a leftover one is
        // replaced by the next download.
        let _ = fs::remove_dir_all(path);
    }

    fn which(&self, name: &str) -> Option<String> {
        self.worktree.which(name)
    }

    fn set_downloading(&mut self, downloading: bool) {
        let status = if downloading {
            LanguageServerInstallationStatus::Downloading
        } else {
            LanguageServerInstallationStatus::None
        };
        zed::set_language_server_installation_status(self.id, &status);
    }
}

impl zed::Extension for VlieExtension {
    fn new() -> Self {
        Self
    }

    /// Zed asks for the command only when `lsp.vlie.binary.path` is unset: with
    /// a path it runs that binary itself, with `lsp.vlie.binary.arguments`.
    fn language_server_command(
        &mut self,
        id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Command> {
        let (os, arch) = zed::current_platform();
        let platform = release::platform_name(os.into(), arch.into());
        let program = resolve::resolve(&mut ZedHost { id, worktree }, VERSION, platform)?;
        let binary = LspSettings::for_worktree(SERVER_NAME, worktree)
            .ok()
            .and_then(|settings| settings.binary);
        Ok(settings::command(program, binary, worktree.shell_env()))
    }

    fn language_server_initialization_options(
        &mut self,
        _id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Option<Value>> {
        let user = LspSettings::for_worktree(SERVER_NAME, worktree).ok();
        Ok(settings::initialization_options(user))
    }

    fn language_server_workspace_configuration(
        &mut self,
        _id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Option<Value>> {
        let user = LspSettings::for_worktree(SERVER_NAME, worktree).ok();
        Ok(settings::workspace_configuration(user))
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

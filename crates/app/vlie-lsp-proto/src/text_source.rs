// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Text provenance shared between LSP sessions and CLI output formatters.

/// Whether a command read unsaved editor overlays or on-disk file contents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSource {
    /// Use the editor's overlays over current disk content.
    #[default]
    Overlay,
    /// Use disk content, including for files with editor overlays.
    Disk,
}

impl TextSource {
    /// The stable spelling in command output.
    pub fn name(self) -> &'static str {
        match self {
            Self::Overlay => "overlay",
            Self::Disk => "disk",
        }
    }
}

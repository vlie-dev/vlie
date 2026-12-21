// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Events emitted by the parser, post-processed by TreeSink into a green tree.

use vlie_common::{DiagnosticKind, SyntaxKind};

/// Events emitted by the parser. Post-processed by TreeSink into a green tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    /// Start a new composite node. `forward_parent` links to a later Start
    /// event that should become this node's parent (enables `precede` without
    /// rewriting the event list).
    Start {
        kind: SyntaxKind,
        forward_parent: Option<u32>,
    },

    /// Consume a token from the source.
    Token {
        kind: SyntaxKind,
        /// How many raw tokens this event covers.
        /// - `1` for normal tokens.
        /// - `0` for the first part of a split token (see `bump_split()`).
        n_raw_tokens: u8,
    },

    /// Finish the most recently opened node.
    Finish,

    /// Placeholder — a Start event that hasn't been committed yet.
    /// Used by Marker before `complete()` is called.
    Placeholder,

    /// Parse error with typed diagnostic kind.
    Error {
        /// Byte offset in source where the error occurred.
        /// None means use the current text_pos in TreeSink.
        offset: Option<u32>,
        /// Typed diagnostic kind — carries all info needed to reconstruct the message.
        kind: DiagnosticKind,
        /// Token kinds that would have been valid here, for `vlie check`'s
        /// AI-agent output mode (issue #318). Empty for the overwhelming
        /// majority of call sites, which don't record this.
        expected: Box<[SyntaxKind]>,
        /// What text the error's range covers from its offset.
        span: ErrorSpan,
        /// Where javac reports the error, when that isn't its range's start:
        /// the end of the token before an unexpected one, or past a
        /// construct javac reports once it has read it.
        reported_at: Option<u32>,
    },
}

/// The text a parse error's range covers, from the error's offset.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ErrorSpan {
    /// The next significant token, the one the parser stands at, or the last
    /// character of the file when none follows.
    NextToken,
    /// Text the parser already read, up to this end offset.
    Over(u32),
    /// No text: the point where a missing token belongs, at the end of the
    /// token before it, or the end of the file.
    Point,
}

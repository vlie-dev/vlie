// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scenario catalog of RES-1050, groups A to Q, as data (ADR-0488).
//!
//! Each entry names the capability a server must advertise for the scenario
//! to run, the protocol events that start and stop its clock (REQ-3931) and
//! how its figure is summarized. SPC-0831 lists the same identifiers, and a
//! test fails when the two lists differ.

use super::record::Kind;

/// One scenario of the catalog.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Spec {
    /// The catalog identifier, such as `E2`.
    pub id: &'static str,
    /// What the scenario measures.
    pub title: &'static str,
    /// The `ServerCapabilities` field the server must advertise, or `None`
    /// when every server takes part.
    pub capability: Option<&'static str>,
    /// The event that starts the clock.
    pub start: &'static str,
    /// The event that stops it.
    pub stop: &'static str,
    pub kind: Kind,
}

impl Spec {
    /// The group letter, `A` to `Q`.
    pub(crate) fn group(&self) -> char {
        self.id.chars().next().unwrap_or('?')
    }
}

/// The scenario with identifier `id`.
pub(crate) fn find(id: &str) -> Option<&'static Spec> {
    CATALOG.iter().find(|s| s.id == id)
}

/// Where the catalog lists `id`, after every entry when it doesn't.
pub(crate) fn order(id: &str) -> usize {
    CATALOG
        .iter()
        .position(|s| s.id == id)
        .unwrap_or(CATALOG.len())
}

const SPAWN: &str = "process spawn";
const REQUEST: &str = "request first byte";
const RESPONSE: &str = "response first byte";
const LAST: &str = "response last byte";
const EDIT: &str = "didChange first byte";
const DIAGNOSTICS: &str = "correct diagnostics first byte";

const fn spec(
    id: &'static str,
    title: &'static str,
    capability: Option<&'static str>,
    start: &'static str,
    stop: &'static str,
    kind: Kind,
) -> Spec {
    Spec {
        id,
        title,
        capability,
        start,
        stop,
        kind,
    }
}

const fn request(id: &'static str, title: &'static str, capability: &'static str) -> Spec {
    spec(
        id,
        title,
        Some(capability),
        REQUEST,
        RESPONSE,
        Kind::PerRequest,
    )
}

const fn listing(id: &'static str, title: &'static str, capability: &'static str) -> Spec {
    spec(id, title, Some(capability), REQUEST, LAST, Kind::PerRequest)
}

use Kind::{PerRequest, PerRun};

/// Every scenario, in catalog order.
pub(crate) const CATALOG: &[Spec] = &[
    // A. Lifecycle and startup.
    spec(
        "A1",
        "spawn to initialize answer",
        None,
        SPAWN,
        "initialize response first byte",
        PerRun,
    ),
    spec(
        "A2",
        "initialized to first syntax answer",
        None,
        "initialized first byte",
        "documentSymbol response first byte",
        PerRun,
    ),
    spec(
        "A3",
        "spawn to first syntax answer, per first-file kind",
        None,
        SPAWN,
        "documentSymbol response first byte",
        PerRun,
    ),
    spec(
        "A4",
        "spawn to first syntax answer, per cache state",
        None,
        SPAWN,
        "documentSymbol response first byte",
        PerRun,
    ),
    spec(
        "A5",
        "a file opened after indexed",
        None,
        "didOpen first byte",
        "documentSymbol response first byte",
        PerRun,
    ),
    spec(
        "A6",
        "shutdown to exit",
        None,
        "shutdown first byte",
        "process exit",
        PerRun,
    ),
    spec(
        "A7",
        "build import or model preparation",
        None,
        "import start",
        "import end",
        PerRun,
    ),
    spec(
        "A8",
        "each cold milestone from a project with no model",
        None,
        "import start or process spawn",
        "milestone reached",
        PerRun,
    ),
    // B. Readiness milestones.
    spec(
        "B1",
        "milestone: initialize answer",
        None,
        SPAWN,
        "initialize response first byte",
        PerRun,
    ),
    spec(
        "B2",
        "milestone: first syntax answer",
        None,
        SPAWN,
        "passing documentSymbol first byte",
        PerRun,
    ),
    spec(
        "B3",
        "milestone: first semantic answer",
        None,
        SPAWN,
        "passing definition first byte",
        PerRun,
    ),
    spec(
        "B4",
        "milestone: first diagnostics",
        None,
        SPAWN,
        DIAGNOSTICS,
        PerRun,
    ),
    spec(
        "B5",
        "milestone: indexed",
        None,
        SPAWN,
        "indexed signals and a passing probe",
        PerRun,
    ),
    spec(
        "B6",
        "milestone: settled",
        None,
        SPAWN,
        "settled signals and a passing probe",
        PerRun,
    ),
    // C. Document sync and edits.
    spec(
        "C1",
        "typing a method body at 10, 50 and 150 ms per keystroke",
        Some("textDocumentSync"),
        EDIT,
        "foldingRange response first byte",
        PerRequest,
    ),
    spec(
        "C2",
        "typing with completion after each keystroke",
        Some("completionProvider"),
        EDIT,
        "completion response first byte",
        PerRequest,
    ),
    spec(
        "C3",
        "signature edit",
        Some("textDocumentSync"),
        EDIT,
        DIAGNOSTICS,
        PerRequest,
    ),
    spec(
        "C4",
        "import added and removed",
        Some("textDocumentSync"),
        EDIT,
        DIAGNOSTICS,
        PerRequest,
    ),
    spec(
        "C5",
        "new buffer",
        Some("textDocumentSync"),
        "didOpen first byte",
        DIAGNOSTICS,
        PerRequest,
    ),
    spec(
        "C6",
        "typing in each advertised sync kind",
        Some("textDocumentSync"),
        EDIT,
        "foldingRange response first byte",
        PerRequest,
    ),
    spec(
        "C7",
        "2,000-line paste",
        Some("textDocumentSync"),
        EDIT,
        DIAGNOSTICS,
        PerRequest,
    ),
    spec(
        "C8",
        "undo of the paste",
        Some("textDocumentSync"),
        EDIT,
        DIAGNOSTICS,
        PerRequest,
    ),
    spec(
        "C9",
        "save",
        Some("textDocumentSync"),
        "didSave first byte",
        DIAGNOSTICS,
        PerRequest,
    ),
    spec(
        "C10",
        "100 edits in one second",
        Some("textDocumentSync"),
        "first didChange first byte",
        "foldingRange response first byte",
        PerRun,
    ),
    spec(
        "C11",
        "close and reopen",
        Some("textDocumentSync"),
        "didOpen first byte",
        "documentSymbol response first byte",
        PerRequest,
    ),
    // D. Diagnostics.
    spec(
        "D1",
        "diagnostics after a body edit",
        None,
        EDIT,
        DIAGNOSTICS,
        PerRequest,
    ),
    spec(
        "D2",
        "diagnostics after a signature edit, to every dependent",
        None,
        EDIT,
        "every dependent's correct diagnostics",
        PerRequest,
    ),
    spec(
        "D3",
        "diagnostics in each mode, pull and push",
        None,
        EDIT,
        DIAGNOSTICS,
        PerRequest,
    ),
    spec(
        "D4",
        "an error fixed",
        None,
        EDIT,
        "empty diagnostics first byte",
        PerRequest,
    ),
    spec(
        "D5",
        "workspace diagnostics",
        Some("diagnosticProvider"),
        REQUEST,
        LAST,
        PerRequest,
    ),
    // E. Completion.
    request(
        "E1",
        "completion after a dot, empty prefix",
        "completionProvider",
    ),
    spec(
        "E2",
        "completion at one, two and three typed characters",
        Some("completionProvider"),
        EDIT,
        "completion response first byte",
        PerRequest,
    ),
    request("E3", "completion of a static member", "completionProvider"),
    request(
        "E4",
        "completion of unqualified names",
        "completionProvider",
    ),
    request(
        "E5",
        "completion of a type not imported",
        "completionProvider",
    ),
    request(
        "E6",
        "completion of a constructor after new",
        "completionProvider",
    ),
    request(
        "E7",
        "completion at a statement start",
        "completionProvider",
    ),
    request("E8", "completion of an annotation", "completionProvider"),
    request("E9", "completion of a Javadoc tag", "completionProvider"),
    request(
        "E10",
        "completion on a lambda parameter",
        "completionProvider",
    ),
    request("E11", "completion on a generic chain", "completionProvider"),
    request("E12", "completion after ::", "completionProvider"),
    request("E13", "completion of an override", "completionProvider"),
    request(
        "E14",
        "completion in a string and a comment, expecting none",
        "completionProvider",
    ),
    request(
        "E15",
        "completionItem/resolve with the import edit",
        "completionProvider",
    ),
    listing("E16", "the largest completion list", "completionProvider"),
    request("E17", "completion in broken code", "completionProvider"),
    // F. Signature help and hover.
    request("F1", "signature help after (", "signatureHelpProvider"),
    request("F2", "active parameter after ,", "signatureHelpProvider"),
    request("F3", "hover on a project symbol", "hoverProvider"),
    request("F4", "hover on a library type", "hoverProvider"),
    request("F5", "hover on a generic local", "hoverProvider"),
    // G. Navigation.
    request("G1", "definition in the project", "definitionProvider"),
    request(
        "G2",
        "definition into a library class",
        "definitionProvider",
    ),
    request("G3", "definition into the JDK", "definitionProvider"),
    request(
        "G4",
        "type definition and declaration",
        "typeDefinitionProvider",
    ),
    listing(
        "G5",
        "implementation with many implementors",
        "implementationProvider",
    ),
    listing(
        "G6",
        "references on a local, a private method and a common name",
        "referencesProvider",
    ),
    request("G7", "document highlight", "documentHighlightProvider"),
    listing("G8", "call hierarchy", "callHierarchyProvider"),
    listing("G9", "type hierarchy", "typeHierarchyProvider"),
    // H. Symbols.
    listing(
        "H1",
        "document symbols, largest file",
        "documentSymbolProvider",
    ),
    listing(
        "H2",
        "document symbols, smallest file",
        "documentSymbolProvider",
    ),
    listing(
        "H3",
        "workspace symbol, exact name",
        "workspaceSymbolProvider",
    ),
    listing("H4", "workspace symbol, prefix", "workspaceSymbolProvider"),
    listing(
        "H5",
        "workspace symbol, capital-letter abbreviation",
        "workspaceSymbolProvider",
    ),
    listing(
        "H6",
        "workspace symbol, empty and broad query",
        "workspaceSymbolProvider",
    ),
    listing(
        "H7",
        "workspace symbol before and after indexed",
        "workspaceSymbolProvider",
    ),
    // I. Refactoring and code actions.
    request("I1", "prepareRename", "renameProvider"),
    listing("I2", "rename", "renameProvider"),
    request(
        "I3",
        "quickfix code action for an unresolved import",
        "codeActionProvider",
    ),
    request("I4", "organize imports", "codeActionProvider"),
    request("I5", "extract local", "codeActionProvider"),
    request("I6", "codeAction/resolve", "codeActionProvider"),
    // J. Formatting.
    listing("J1", "document formatting", "documentFormattingProvider"),
    request("J2", "range formatting", "documentRangeFormattingProvider"),
    request(
        "J3",
        "on-type formatting",
        "documentOnTypeFormattingProvider",
    ),
    request(
        "J4",
        "formatting an already formatted file",
        "documentFormattingProvider",
    ),
    // K. Syntax-class requests.
    listing("K1", "folding ranges", "foldingRangeProvider"),
    request("K2", "selection range", "selectionRangeProvider"),
    request("K3", "linked editing range", "linkedEditingRangeProvider"),
    request("K4", "document links", "documentLinkProvider"),
    listing("K5", "semantic tokens, full", "semanticTokensProvider"),
    spec(
        "K6",
        "semantic tokens, delta after an edit",
        Some("semanticTokensProvider"),
        EDIT,
        LAST,
        PerRequest,
    ),
    request("K7", "semantic tokens, range", "semanticTokensProvider"),
    // L. Inlay hints, code lenses and inline values.
    listing("L1", "inlay hints", "inlayHintProvider"),
    request("L2", "inlay hint resolve", "inlayHintProvider"),
    listing("L3", "code lens", "codeLensProvider"),
    request("L4", "code lens resolve", "codeLensProvider"),
    request("L5", "inline values", "inlineValueProvider"),
    // M. Cancellation and concurrency.
    spec(
        "M1",
        "cancellation of a long request",
        Some("workspaceSymbolProvider"),
        "$/cancelRequest first byte",
        RESPONSE,
        PerRequest,
    ),
    request(
        "M2",
        "five completions in flight, newest wins",
        "completionProvider",
    ),
    spec(
        "M3",
        "requests before indexed",
        None,
        REQUEST,
        RESPONSE,
        PerRequest,
    ),
    spec(
        "M4",
        "a mixed storm of 100 requests a second for 30 s",
        None,
        REQUEST,
        RESPONSE,
        PerRequest,
    ),
    spec(
        "M5",
        "an edit while references run",
        Some("referencesProvider"),
        EDIT,
        DIAGNOSTICS,
        PerRequest,
    ),
    // N. Resources.
    spec(
        "N1",
        "process-tree resident memory, peak",
        None,
        SPAWN,
        "session end",
        PerRun,
    ),
    spec(
        "N2",
        "processor time per group",
        None,
        "group start",
        "group end",
        PerRun,
    ),
    spec(
        "N3",
        "resident memory after every document closes",
        None,
        "last didClose",
        "memory settled",
        PerRun,
    ),
    spec(
        "N4",
        "persisted-state size",
        None,
        "before spawn",
        "after exit",
        PerRun,
    ),
    // O. Long session.
    spec(
        "O1",
        "5,000 edits at 150 ms, per 500-edit window",
        Some("textDocumentSync"),
        EDIT,
        "completion response first byte",
        PerRequest,
    ),
    // P. Broken code.
    spec(
        "P1",
        "symbols, completion and diagnostics on broken files",
        None,
        "didOpen first byte",
        RESPONSE,
        PerRequest,
    ),
    // Q. File-system events.
    spec(
        "Q1",
        "a file created on disk",
        None,
        "didChangeWatchedFiles first byte",
        "passing workspace symbol first byte",
        PerRequest,
    ),
    spec(
        "Q2",
        "a file deleted on disk",
        None,
        "didChangeWatchedFiles first byte",
        "passing references first byte",
        PerRequest,
    ),
    spec(
        "Q3",
        "a client rename through willRenameFiles",
        None,
        REQUEST,
        RESPONSE,
        PerRequest,
    ),
    spec(
        "Q4",
        "200 files changed at once",
        None,
        "didChangeWatchedFiles first byte",
        "passing workspace symbol first byte",
        PerRun,
    ),
    spec(
        "Q5",
        "discovery with the watcher capability off",
        None,
        "file written",
        "passing workspace symbol first byte",
        PerRequest,
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The identifiers SPC-0831's catalog table lists, read from the
    /// specification itself.
    fn specified() -> BTreeSet<String> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../project/specs/SPC-0831-server-comparison.md"
        );
        let text = std::fs::read_to_string(path).unwrap();
        let table = text
            .split("### Scenarios")
            .nth(1)
            .unwrap()
            .split("### Resources")
            .next()
            .unwrap();
        let mut ids = BTreeSet::new();
        for line in table
            .lines()
            .filter(|l| l.starts_with("| ") && !l.starts_with("| Group"))
        {
            for word in line.split(|c: char| !c.is_ascii_alphanumeric()) {
                let mut chars = word.chars();
                let is_id = chars.next().is_some_and(|c| ('A'..='Q').contains(&c))
                    && word.len() <= 3
                    && chars.clone().count() > 0
                    && chars.all(|c| c.is_ascii_digit());
                if is_id {
                    ids.insert(word.to_string());
                }
            }
        }
        ids
    }

    #[test]
    fn the_catalog_matches_the_specification() {
        let catalog: BTreeSet<String> = CATALOG.iter().map(|s| s.id.to_string()).collect();
        let specified = specified();
        let missing: Vec<_> = specified.difference(&catalog).collect();
        let extra: Vec<_> = catalog.difference(&specified).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "in SPC-0831 only: {missing:?}; in the catalog only: {extra:?}"
        );
        assert_eq!(CATALOG.len(), catalog.len(), "an identifier repeats");
    }

    #[test]
    fn the_catalog_has_every_group_a_to_q_in_order() {
        let groups: Vec<char> = CATALOG.iter().map(Spec::group).collect();
        let mut sorted = groups.clone();
        sorted.sort();
        assert_eq!(groups, sorted);
        let distinct: BTreeSet<char> = groups.into_iter().collect();
        assert_eq!(distinct, ('A'..='Q').collect());
    }
}

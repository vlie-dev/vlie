// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The one payload a client hands back (ADR-0456).
//!
//! A completion item, a code action or a hierarchy item carries a
//! [`ResolveData`] in its `data`, and the resolve request or follow-up reads
//! it back. The payload names its document and the content hash of the text
//! it was computed on, so a handler tells a payload for the current text
//! from one for a text that has changed since, and never acts on offsets
//! from the old one. A version field makes a payload from another server
//! version name nothing, which a client that keeps items across a restart
//! can send.

use gen_lsp_types::Uri;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use vlie_common::ContentHash;
use vlie_service::fixes::{ActionAnchor, FixData};
use vlie_service::symbol::SymbolId;

/// The payload format; a payload of any other version names nothing.
const VERSION: u32 = 2;

/// What a client hands back to resolve an item or follow it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveData {
    #[serde(rename = "v")]
    version: u32,
    /// The document the item was computed on.
    pub uri: String,
    /// That document's content hash when it was, in hex.
    hash: String,
    /// What the item is.
    pub item: ResolveItem,
}

/// One kind of item, with what resolving it needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ResolveItem {
    /// A completion item: the symbol it inserts, or the offset of the local
    /// it names in its own document.
    Completion {
        /// The type or member, when the item names one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        symbol: Option<SymbolId>,
        /// A local's declaration offset, which only the same text means.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        local: Option<u32>,
        /// The type the item imports, whose edit resolve computes for a
        /// client that resolves `additionalTextEdits`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        import: Option<String>,
    },
    /// A code action: its title, which names what it does, and its fix.
    Action {
        /// The title, by which the action is found again on a changed text.
        title: String,
        /// The fix, whose offsets belong to the hashed text.
        fix: FixData,
        /// The diagnostic that offered the fix, absent for source actions and refactorings.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<ActionAnchor>,
    },
    /// A documentation reference identified by the link range on the hashed text.
    DocumentLink,
    /// A hierarchy item's declaration.
    Symbol {
        /// The type or member.
        symbol: SymbolId,
    },
    /// An anonymous class's hierarchy item, found again at the `new`
    /// expression its selection starts, in the same text only.
    Anonymous {
        /// The selection's start offset.
        offset: u32,
    },
    /// A code lens: the declaration it counts, and what it counts.
    Lens {
        /// The declaration.
        symbol: SymbolId,
        /// What the lens counts.
        counts: vlie_service::lenses::LensKind,
    },
    /// An inlay hint: the declaration each label part names, which doesn't
    /// depend on the text (ADR-0466).
    InlayHint {
        /// One entry per label part.
        parts: Vec<Option<SymbolId>>,
    },
}

impl ResolveData {
    /// The payload of `item`, computed on the text of the document `uri`
    /// whose content hash is `hash`. A list request hashes its text once
    /// for all its items.
    pub fn new(uri: &Uri, hash: &ContentHash, item: ResolveItem) -> Self {
        ResolveData {
            version: VERSION,
            uri: uri.0.clone(),
            hash: hash.to_string(),
            item,
        }
    }

    /// The payload as an item's `data`.
    pub fn to_value(&self) -> Option<Value> {
        serde_json::to_value(self).ok()
    }

    /// The payload a client handed back, or `None` for data that isn't one
    /// of this version's: the client sends it as it was given, so anything
    /// else names nothing.
    pub fn from_value(data: Option<&Value>) -> Option<Self> {
        let found: ResolveData = serde_json::from_value(data?.clone()).ok()?;
        (found.version == VERSION).then_some(found)
    }

    /// The document's URI.
    pub fn document(&self) -> Uri {
        Uri(self.uri.clone())
    }

    /// Whether `text` is the text the payload was computed on, so its
    /// offsets still mean what they meant.
    pub fn is_current(&self, text: &str) -> bool {
        ContentHash::of(text).to_string() == self.hash
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload() -> ResolveData {
        ResolveData::new(
            &Uri("file:///w/A.java".to_owned()),
            &ContentHash::of("class A {}"),
            ResolveItem::Action {
                title: "Remove unused import 'java.util.List'".to_owned(),
                fix: FixData::RemoveImport { start: 0, end: 22 },
                anchor: Some(ActionAnchor {
                    code: "J50001".into(),
                    args: vec!["java.util.List".into()],
                    ordinal: 0,
                    count: 1,
                }),
            },
        )
    }

    #[test]
    fn a_payload_round_trips_and_knows_its_text() {
        let data = payload();
        let back = ResolveData::from_value(data.to_value().as_ref()).unwrap();
        assert_eq!(back, data);
        assert!(back.is_current("class A {}"));
        assert!(!back.is_current("// edited\nclass A {}"));
    }

    #[test]
    fn a_payload_of_another_version_or_shape_names_nothing() {
        let mut value = payload().to_value().unwrap();
        value["v"] = 1.into();
        assert!(ResolveData::from_value(Some(&value)).is_none());
        let old = serde_json::json!({"uri": "file:///w/A.java", "fix": {"fix": "addImport", "fqn": "p.H"}});
        assert!(ResolveData::from_value(Some(&old)).is_none());
        assert!(ResolveData::from_value(None).is_none());
    }
}

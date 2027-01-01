// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_protocol::{position::Encoding, text::Text};

#[test]
fn document_hash_is_lazy_and_shared_by_converted_places() {
    let text = Text::new("class A {}".into(), Encoding::Utf16);
    assert!(text.cached_hash().is_none());
    let hash = text.content_hash();
    assert_eq!(text.cached_hash(), Some(hash));
    assert_eq!(hash, vlie_core::ContentHash::of("class A {}"));
    assert_eq!(text.content_hash(), hash);
}

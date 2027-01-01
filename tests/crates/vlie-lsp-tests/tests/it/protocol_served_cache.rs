// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_editor_state::library_documents::Served;

const MAX_SERVED: usize = 256;

#[test]
fn served_cache_evicts_oldest_beyond_cap() {
    let mut served = Served::default();
    for index in 0..MAX_SERVED {
        served.serve(format!("doc/{index}.java"), index as u64);
    }
    assert_eq!(served.len(), MAX_SERVED);

    served.serve("doc/0.java".to_owned(), 999);
    assert_eq!(served.len(), MAX_SERVED);

    served.serve(format!("doc/{MAX_SERVED}.java"), MAX_SERVED as u64);
    assert_eq!(served.len(), MAX_SERVED);
    assert_eq!(served.order_len(), MAX_SERVED);
    assert_eq!(
        served
            .snapshot()
            .into_iter()
            .find(|(path, _)| path == "doc/0.java")
            .map(|(_, hash)| hash),
        Some(999)
    );
    assert!(!served.contains_key("doc/1.java"));
    assert!(served.contains_key(&format!("doc/{MAX_SERVED}.java")));

    served.forget("doc/0.java");
    assert_eq!(served.len(), MAX_SERVED - 1);
    assert_eq!(served.order_len(), MAX_SERVED - 1);
}

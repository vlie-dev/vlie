// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::ProgressToken;
use vlie_lsp_protocol::partial::Streams;

#[test]
fn finished_streams_reuse_small_allocations_and_reclaim_bursts() {
    let streams = Streams::default();
    let register = |id| {
        streams
            .register(ProgressToken::Int(id), "textDocument/references")
            .unwrap()
    };
    drop(register(0));
    let capacity = streams.registration_load().1;
    assert!(capacity > 0);
    for id in 1..16 {
        drop(register(id));
        assert_eq!(streams.registration_load().1, capacity, "stream {id}");
    }
    let burst: Vec<_> = (0..1000).map(register).collect();
    drop(burst);
    let (count, capacity) = streams.registration_load();
    assert_eq!(count, 0);
    assert!((1..=64).contains(&capacity));
}

// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{Location, Range};
use vlie_lsp::{
    convert::Converter,
    navigation::{Partial, ReferenceSink},
    server::ServerState,
};
use vlie_lsp_tests::wire::Wire;
use vlie_salsa::VlieDatabase;

#[tokio::test]
async fn retry_rejects_locations_absent_from_the_completed_answer() {
    let (client, _wire) = Wire::capture();
    let state = ServerState::new(client);
    let db = VlieDatabase::new();
    let uris = state.uri_mapper();
    let location = Location {
        uri: gen_lsp_types::Uri("file:///Target.java".into()),
        range: Range::default(),
    };
    let token = gen_lsp_types::ProgressToken::String("references".into());
    let _guard = state
        .client()
        .partials()
        .register(token.clone(), "textDocument/references")
        .unwrap();
    let partial = Partial::new(state.client().partial_sender(token).unwrap());
    partial.send(vec![location.clone()]).unwrap();
    let sink = || {
        ReferenceSink::new(
            Converter::new(&db, &uris, state.encoding),
            Some(partial.clone()),
        )
    };
    let changed = sink().finish().unwrap_err();
    assert_eq!(changed.code, async_lsp::ErrorCode::CONTENT_MODIFIED);
    let mut unchanged = sink();
    unchanged.take(vec![location]);
    assert_eq!(unchanged.finish().unwrap(), Vec::<Location>::new());
}

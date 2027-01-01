// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Wire tests over the public full-router boundary.

use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp_runtime::guard::tests::Wire;

mod registration_tests;
mod window_tests;
mod workspace_protocol_tests;

fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Wire {
    Wire::serve(move |router| {
        vlie_lsp::register_handlers(router);
        extend(router);
    })
}

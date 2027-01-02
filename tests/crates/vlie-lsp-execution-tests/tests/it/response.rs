// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use async_lsp::{ErrorCode, ResponseError};
use vlie_lsp_execution::response::answer;
use vlie_lsp_scheduling::execution::Run;

const METHOD: &str = "textDocument/hover";

fn answered(ended: Result<u8, Run<u8>>) -> Result<u8, ResponseError> {
    let cancelled = ResponseError::new(ErrorCode::CONTENT_MODIFIED, "the project changed");
    answer(METHOD, ended, cancelled)
}

/// REQ-8309, REQ-9817: a request that ran answers its value, a cancelled
/// one the error its caller chose, a failed one its own error, and only a
/// panic an internal error.
#[test]
fn each_ending_answers_with_its_own_code() {
    assert_eq!(answered(Ok(4)).unwrap(), 4);
    let failed = ResponseError::new(ErrorCode::REQUEST_FAILED, "no index");
    for (ended, code) in [
        (Run::Cancelled, ErrorCode::CONTENT_MODIFIED),
        (Run::Failed(failed), ErrorCode::REQUEST_FAILED),
        (Run::Panicked("boom".into()), ErrorCode::INTERNAL_ERROR),
        (Run::Propagated, ErrorCode::INTERNAL_ERROR),
    ] {
        let shown = format!("{code:?}");
        assert_eq!(answered(Err(ended)).unwrap_err().code, code, "{shown}");
    }
}

/// An internal error names the request it failed, and the panic itself when
/// this request met it first.
#[test]
fn an_internal_error_names_the_request_and_its_panic() {
    let panicked = answered(Err(Run::Panicked("boom".into()))).unwrap_err();
    assert!(panicked.message.contains(METHOD), "{}", panicked.message);
    assert!(panicked.message.contains("boom"), "{}", panicked.message);
    let propagated = answered(Err(Run::Propagated)).unwrap_err();
    assert!(
        propagated.message.contains(METHOD),
        "{}",
        propagated.message
    );
}

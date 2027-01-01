// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Responses for completed analysis work.

use async_lsp::{ErrorCode, ResponseError};
use vlie_lsp_scheduling::execution::Run;
use crate::PROPAGATED;

/// What request `method` answers for how its last run ended, with
/// `cancelled` the error a cancellation gets.
pub fn answer<T>(
    method: &str,
    ended: Result<T, Run<T>>,
    cancelled: ResponseError,
) -> Result<T, ResponseError> {
    match ended {
        Ok(value) => Ok(value),
        Err(Run::Panicked(message)) => {
            vlie_lsp_protocol::logging::record_panic(Some(method), None);
            Err(ResponseError::new(
                ErrorCode::INTERNAL_ERROR,
                format_args!("{method} panicked: {message}"),
            ))
        }
        Err(Run::Propagated) => Err(ResponseError::new(
            ErrorCode::INTERNAL_ERROR,
            format_args!("{method} {PROPAGATED}"),
        )),
        Err(Run::Failed(error)) => Err(error),
        Err(Run::Gated(cause)) => {
            let mut error = cancelled;
            error.message = format!("a script's {} cancelled {method}", cause.describe());
            Err(error)
        }
        Err(Run::Cancelled | Run::Done(_)) => Err(cancelled),
    }
}


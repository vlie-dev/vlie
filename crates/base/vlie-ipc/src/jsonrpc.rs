// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The framing and the envelopes of the JSON-RPC messages an editor and a language server exchange.
//!
//! Every Vlie process on the way between them frames through [`FrameDecoder`] and reads a message
//! through [`Envelope::read`], so a message is cut, limited and refused by the same rules wherever
//! it is looked at. Nothing here decodes a payload.

mod envelope;
mod frame;

pub use envelope::{Envelope, INTERNAL_ERROR, INVALID_REQUEST, Id, PARSE_ERROR, Rejection};
#[cfg(feature = "test-utils")]
pub use frame::Work;
pub use frame::{RETAINED, Frame, FrameDecoder, FrameError, MAX_BODY, MAX_HEADER, encode};

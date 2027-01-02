// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ipc::{Address, Listener, Token};

/// Bind the listener on a system-assigned loopback port and obtain its address
/// while the listener still owns it.
pub(super) async fn listening(token: &str) -> (Listener, Address) {
    let address = "tcp://127.0.0.1:0".parse().unwrap();
    let listener = Listener::bind_at(&address, Token::new(token))
        .await
        .unwrap();
    let bound = listener.tcp_address().unwrap().unwrap();
    assert_ne!(bound.port(), 0);
    (listener, format!("tcp://{bound}").parse().unwrap())
}

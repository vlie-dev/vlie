// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor verification contracts exercised without installed editor clients.

use vlie_test_support as _;

#[path = "editor_checks/cases.rs"]
mod cases;
#[path = "editor_checks/emacs.rs"]
mod emacs;
#[path = "editor_checks/helix.rs"]
mod helix;
#[path = "editor_checks/host.rs"]
mod host;
#[path = "editor_checks/input_server.rs"]
mod input_server;
#[path = "editor_checks/neovim.rs"]
mod neovim;

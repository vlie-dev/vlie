// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Comparison driver, catalog, record, milestone and session contracts.

use vlie_test_support as _;

#[path = "driver/arguments.rs"]
mod arguments;
#[path = "driver/catalog.rs"]
mod catalog;
#[path = "driver/driver.rs"]
mod driver;
#[path = "driver/milestones.rs"]
mod milestones;
#[path = "driver/record.rs"]
mod record;
#[path = "driver/registration.rs"]
mod registration;
#[path = "driver/session.rs"]
mod session;

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The capture of the diagnostics the build's own javac reports while
//! `vlie sync` runs its compile (ADR-0592).
//!
//! The sync builds the javac plugin `tools/vlie-capture/VlieCapture.java`
//! with the JDK a compile runs on into Vlie's cache, and runs the build's
//! compile with the plugin on javac's processor or class path: Maven through
//! the plugin's own `main` as the forked compiler's executable, Gradle through
//! its init script, whose compile tasks ask the running sync for the plugin of
//! their own JDK. Each compilation writes lines of JSON into the sync's
//! capture directory; [`collect()`] reads them, checks each line where it
//! enters, and writes `.vlie/captured.json` beside the project model.

pub mod collect;
pub mod exchange;
pub mod kit;
mod record;

pub use collect::collect;
pub use collect::drop_recompiled;
pub use kit::{CaptureKit, KitError};
pub use record::discard_captured;
pub use record::{
    CAPTURED_FILE, CAPTURED_VERSION, CapturedClass, CapturedCompilation, CapturedDiagnostic,
    CapturedModel, load_captured, write_captured,
};

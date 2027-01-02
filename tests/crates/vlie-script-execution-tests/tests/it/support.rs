// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_core::Language;
use vlie_extension_starlark::Stability;
use vlie_salsa::VlieDatabase;
use vlie_script_execution::{Limits, run::Run, snapshot::Snapshot};
use vlie_test_mocks::TestDb;

pub const ROOT: &str = "/w";

pub fn workspace(files: &[(&str, &str)]) -> TestDb {
    let mut db = TestDb::new();
    for (path, text) in files {
        let language = if path.ends_with(".kt") {
            Language::Kotlin
        } else {
            Language::Java
        };
        db.add_file_at(&format!("{ROOT}/{path}"), text, language);
    }
    db.seal_workspace();
    db
}

pub use vlie_test_mocks::MemoryScriptAnalysis;

pub fn run(db: &VlieDatabase, limits: Limits) -> Run {
    Run::new(
        Snapshot {
            db: db.clone(),
            root: ROOT.into(),
            analysis: Arc::new(MemoryScriptAnalysis::default()),
            scripts: vlie_script_api::packaged_scripts(Vec::new),
        },
        Stability::Experimental,
        limits,
        false,
        None,
        None,
    )
}

// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Diagnostic as LspDiagnostic;
use vlie_lsp_protocol::diagnostics::FileReport;
use vlie_lsp_delivery::descriptors::Descriptors;

#[cfg(unix)]
#[test]
fn descriptor_aliases_share_one_report() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("build.gradle.kts");
    let alias = directory.path().join("alias.kts");
    std::fs::write(&path, "plugins {}").unwrap();
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    let mut descriptors = Descriptors::default();
    let mut report = FileReport::empty();
    report.items.push(LspDiagnostic::default());
    descriptors.insert(path.clone(), report);
    assert_eq!(descriptors.take(&alias).unwrap().items.len(), 1);
    assert!(descriptors.take(&path).is_none());
}

// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_sync_inputs::hashes::referenced_build_inputs_from;
use vlie_test_mocks::MemoryWorkspaceSource;
use vlie_test_support as _;

/// REQ-0678: a comment of `maven.config` names no file, and neither does
/// an option without a value.
#[test]
fn maven_options_name_files_outside_comments() {
    let text = "# -s old.xml\n-T1C\n-s\nnew.xml\n  #--toolchains=t.xml\n\
                --global-settings=\n-gt global.xml\n--toolchains=own.xml\n";
    let root = std::path::absolute("virtual-maven-options").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    let options = Path::new(".mvn/maven.config");
    source.file(root.join(options), text);
    assert_eq!(
        referenced_build_inputs_from(&source, &root, [options]),
        [".mvn/maven.config", "global.xml", "new.xml", "own.xml"].map(PathBuf::from)
    );
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlied_engine::watch::emit_watch_output;

#[test]
fn emit_watch_output_writes_and_overwrites_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let out_path = tmp.path().join("watch.compact");

    emit_watch_output(
        "A.java:1:1:1:6: error: J01001: first\n",
        Some(&out_path),
        &mut std::io::sink(),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&out_path).unwrap(),
        "A.java:1:1:1:6: error: J01001: first\n"
    );

    emit_watch_output(
        "B.java:2:1:2:4: error: J01001: second\n",
        Some(&out_path),
        &mut std::io::sink(),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&out_path).unwrap(),
        "B.java:2:1:2:4: error: J01001: second\n"
    );
}

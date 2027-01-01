// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::{fs, process::Command};
    use vlie_oracle::oracle::type_records::*;

    #[test]
    fn reused_capture_requires_new_output() {
        let scratch = tempfile::tempdir().expect("capture directory");
        let path = scratch.path().join("vlie-type-model.json");
        fs::write(&path, "[]").expect("previous capture");
        assert!(read_vlie(&path).unwrap().is_empty());

        configure_vlie(&mut Command::new("vlie"), &path).expect("new capture path");
        assert!(read_vlie(&path).is_err());
    }
}

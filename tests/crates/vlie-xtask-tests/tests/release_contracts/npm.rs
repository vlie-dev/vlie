// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::release::npm::*;
    use std::time::Duration;
    use anyhow::{Result, bail, ensure};

    #[test]
    fn only_a_stable_release_is_the_latest() {
        assert_eq!(dist_tag("1.0.0").unwrap(), "latest");
        assert_eq!(dist_tag("0.0.5-pre-alpha").unwrap(), "next");
        assert!(dist_tag("1.0").is_err());
    }

    #[test]
    fn a_check_is_repeated_ten_times() {
        let mut calls = 0;
        let value = retry(Duration::ZERO, || {
            calls += 1;
            ensure!(calls == 3, "not yet");
            Ok("served")
        });
        assert_eq!(value.unwrap(), "served");
        assert_eq!(calls, 3);
        let mut calls = 0;
        let result: Result<()> = retry(Duration::ZERO, || {
            calls += 1;
            bail!("never")
        });
        assert!(result.is_err());
        assert_eq!(calls, 10);
    }
}

// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use crate::jobs::cases::workspace;
    use std::collections::BTreeMap;

    /// A unit job builds only the external executable targets its test
    /// packages declare, from their real owning manifests.
    #[test]
    fn each_test_package_names_its_exact_fixture_programs() {
        let (_, graph) = workspace();
        let programs = |krate| {
            graph
                .test_programs(krate)
                .expect("declared fixture programs")
        };
        assert!(programs("vlie").is_empty());
        assert_eq!(
            programs("vlie-tests"),
            BTreeMap::from([("vlie", "vlie"), ("vlied", "vlied")])
        );
        assert_eq!(
            programs("vlied-tests"),
            BTreeMap::from([("vlied", "vlied")])
        );
        assert!(programs("vlie-oracle").is_empty());
        assert_eq!(
            programs("vlie-oracle-tests"),
            BTreeMap::from([
                ("vlie", "vlie"),
                ("vlied", "vlied"),
                ("vlie-oracle", "vlie-oracle")
            ])
        );
        assert_eq!(
            programs("vlie-corpus-tests"),
            BTreeMap::from([("vlie-corpus", "vlie-source-conformance-corpus")])
        );
        assert_eq!(
            programs("vlie-xtask-tests"),
            BTreeMap::from([
                ("xtask", "vlie-xtask"),
                ("xtask-test-stub", "vlie-xtask-tests")
            ])
        );
        assert!(programs("vlie-xtask-release").is_empty());
        assert!(programs("vlie-config").is_empty());
    }
}

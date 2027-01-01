// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use semver::{Version, VersionReq};
    use vlie_extension_starlark::manifest::admits_script_api_for;

    #[test]
    fn offered_script_api_includes_minor_zero_for_major_one_and_excludes_zero_zero() {
        let host_v1 = Version::new(1, 2, 0);
        let req_1_0 = VersionReq::parse("=1.0.0").unwrap();
        assert!(admits_script_api_for(&req_1_0, &host_v1));

        let host_v0 = Version::new(0, 2, 0);
        let req_0_0 = VersionReq::parse("=0.0.0").unwrap();
        assert!(!admits_script_api_for(&req_0_0, &host_v0));
        let req_0_1 = VersionReq::parse("=0.1.0").unwrap();
        assert!(admits_script_api_for(&req_0_1, &host_v0));
    }
}

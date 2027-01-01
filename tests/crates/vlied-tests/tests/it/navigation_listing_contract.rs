// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlied_navigation::navigation::inspection::Listing;

#[test]
fn omitted_overloads_count_each_class_once_per_group() {
    let _cache = crate::engine_test_cache();
    let mut listing = Listing::new(1);
    listing.omit_many("A.java", 1);
    listing.omit_many("library.Overloads", 128);
    listing.omit_many("library.Overloads", 64);
    listing.omit_many("library.Empty", 0);
    listing.omit_many("library.Other", 2);
    assert_eq!(listing.omitted().results, 195);
    assert_eq!(listing.omitted().files, 3);
    assert_eq!(listing.test_omitted_file_lookups(), 4);
}

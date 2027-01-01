// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlied_output::output::{escape_github_data, escape_github_property};

#[test]
fn github_escaping_property_eliminates_control_and_delimiter_characters() {
    let chars = [
        'a', 'Z', '0', '/', '\\', '%', '\r', '\n', ':', ',', ' ', '\t', ';', '=', 'é',
    ];
    let mut state: u64 = 0xCAFE_BABE_DEAD_BEEF;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..400 {
        let len = (next() % 24) as usize;
        let mut input = String::new();
        for _ in 0..len {
            input.push(chars[(next() as usize) % chars.len()]);
        }
        let prop = escape_github_property(&input);
        assert!(!prop.contains(['\r', '\n', ':', ',']), "prop={prop:?}");
        let mut rest = prop.as_str();
        while let Some(idx) = rest.find('%') {
            let tail = &rest[idx..];
            assert!(
                tail.starts_with("%25")
                    || tail.starts_with("%0D")
                    || tail.starts_with("%0A")
                    || tail.starts_with("%3A")
                    || tail.starts_with("%2C"),
                "unescaped percent in property: {prop:?}"
            );
            rest = &tail[3..];
        }

        let data = escape_github_data(&input);
        assert!(!data.contains(['\r', '\n']), "data={data:?}");
        let mut rest = data.as_str();
        while let Some(idx) = rest.find('%') {
            let tail = &rest[idx..];
            assert!(
                tail.starts_with("%25") || tail.starts_with("%0D") || tail.starts_with("%0A"),
                "unescaped percent in data: {data:?}"
            );
            rest = &tail[3..];
        }
    }
}

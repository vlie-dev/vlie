// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use vlie_mcp::{PackagedScript, notify::ResourceWatch};

#[test]
fn failed_refresh_preserves_the_snapshot_until_a_successful_read() {
    let watch = ResourceWatch::default();
    let script = |name: &str| PackagedScript {
        name: name.into(),
        description: String::new(),
        arguments: json!({}),
    };
    watch.start_snapshot(vec![script("before")]);
    let generation = watch.generation();
    assert!(!watch.refresh(generation, || panic!("provider failed")));
    assert_eq!(watch.snapshot(), Some(vec![script("before")]));
    assert!(watch.refresh(generation, || vec![script("after")]));
    assert_eq!(watch.snapshot(), Some(vec![script("after")]));
}

#[test]
fn stopped_watch_releases_its_snapshot_even_during_a_refresh() {
    let watch = ResourceWatch::default();
    watch.start_snapshot(Vec::new());
    let generation = watch.generation();
    assert!(!watch.refresh(generation, || {
        watch.stop();
        vec![PackagedScript {
            name: "old".into(),
            description: String::new(),
            arguments: json!({}),
        }]
    }));
    assert!(watch.snapshot().is_none());
    // A new subscriber may install a fresh snapshot before the old read ends.
    watch.start_snapshot(Vec::new());
    assert!(!watch.refresh(generation, || vec![PackagedScript {
        name: "stale".into(),
        description: String::new(),
        arguments: json!({}),
    }]));
    assert_eq!(watch.snapshot(), Some(Vec::new()));
}

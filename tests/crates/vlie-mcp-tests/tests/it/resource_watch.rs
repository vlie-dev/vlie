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

#[test]
fn multiple_listeners_share_a_snapshot_until_the_last_one_stops() {
    let watch = ResourceWatch::default();
    let script = |description: &str, schema| PackagedScript {
        name: "example".into(),
        description: description.into(),
        arguments: schema,
    };
    assert!(watch.snapshot().is_none());
    let initial = vec![script("first", json!({}))];
    let changed = vec![script("second", json!({}))];
    watch.start_snapshot(initial.clone());
    let generation = watch.generation();
    watch.start_snapshot(changed.clone());
    assert_eq!(watch.snapshot(), Some(initial.clone()));
    assert_eq!(watch.generation(), generation);
    assert!(!watch.refresh(generation, || initial));
    assert!(watch.refresh(generation, || changed.clone()));
    assert_eq!(watch.snapshot(), Some(changed.clone()));
    assert!(!watch.refresh(generation, || changed));
    let schema_change = vec![script("second", json!({"type":"integer"}))];
    assert!(watch.refresh(generation, || schema_change.clone()));
    assert_eq!(watch.snapshot(), Some(schema_change));
    watch.stop();
    let stopped = watch.generation();
    assert_ne!(generation, stopped);
    assert!(!watch.refresh(stopped, Vec::new));
    watch.stop();
    assert_eq!(watch.generation(), stopped);
    assert!(watch.snapshot().is_none());
}

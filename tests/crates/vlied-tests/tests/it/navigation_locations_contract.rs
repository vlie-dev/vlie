// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::num::NonZeroUsize;
use vlied_navigation::navigation::*;

#[test]
fn location_limit_preserves_prefix_and_counts_distinct_omitted_paths() {
    let _cache = crate::engine_test_cache();
    let all: Vec<_> = (0..128)
        .map(|index| Location {
            path: format!("source{:03}.java", index / 8),
            line: index + 1,
            column: 1,
            target: format!("target{index}"),
        })
        .collect();
    for (limit, shown, omitted_files) in [
        (None, 128, 0),
        (NonZeroUsize::new(200), 128, 0),
        (NonZeroUsize::new(128), 128, 0),
        (NonZeroUsize::new(1), 1, 16),
        (NonZeroUsize::new(8), 8, 15),
        (NonZeroUsize::new(127), 127, 1),
    ] {
        let mut locations = all.clone();
        assert_eq!(
            omit(&mut locations, limit),
            Omitted {
                results: all.len() - shown,
                files: omitted_files,
            }
        );
        assert_eq!(locations, all[..shown]);
    }
    assert_eq!(
        omit(&mut Vec::new(), NonZeroUsize::new(1)),
        Omitted::default()
    );
}

#[test]
fn scalar_locations_recognize_cr_crlf_and_lf() {
    let _cache = crate::engine_test_cache();
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tracing_subscriber::layer::Context;
    use tracing_subscriber::prelude::*;

    struct IndexBuilds(Arc<AtomicUsize>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for IndexBuilds {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            if event.metadata().target() == "vlied_navigation::location_index" {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    let builds = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(IndexBuilds(Arc::clone(&builds)));
    tracing::subscriber::with_default(subscriber, || {
        let text = "α\r😀b\r\nç\nx";
        let mut indices = LocationIndex::default();
        for (needle, line, column) in [("😀", 2, 1), ("b", 2, 2), ("ç", 3, 1), ("x", 4, 1)] {
            let offset = rowan::TextSize::from(text.find(needle).unwrap() as u32);
            let location = indices
                .position("source.kt".into(), text, offset, "target".into())
                .unwrap();
            assert_eq!((location.line, location.column), (line, column), "{needle}");
        }
    });
    assert_eq!(builds.load(Ordering::Relaxed), 1);
}

#[test]
fn verbatim_windows_logical_paths_are_relative() {
    let _cache = crate::engine_test_cache();
    let root = r"\\?\C:/work/project";
    let path = r"\\?\C:/work/project/src/A.java";
    assert_eq!(shown_path(path, root), "src/A.java");
    assert_eq!(
        map_target_path(&format!("{path}:1:2"), |path| shown_path(path, root)
            .to_owned()),
        "src/A.java:1:2"
    );
    let sibling = r"\\?\C:/work/project-other/A.java";
    assert_eq!(shown_path(sibling, root), sibling);
}

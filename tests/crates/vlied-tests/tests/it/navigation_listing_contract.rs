// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlied_navigation::navigation::inspection::Listing;

#[test]
fn omitted_overloads_count_each_class_once_per_group() {
    let _cache = crate::engine_test_cache();
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tracing_subscriber::layer::Context;
    use tracing_subscriber::prelude::*;

    struct FileLookups(Arc<AtomicUsize>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for FileLookups {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            if event.metadata().target() == "vlied_navigation::omitted_file_lookup" {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    let lookups = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(FileLookups(Arc::clone(&lookups)));
    let _subscriber = tracing::subscriber::set_default(subscriber);
    let mut listing = Listing::new(1);
    listing.omit_many("A.java", 1);
    listing.omit_many("library.Overloads", 128);
    listing.omit_many("library.Overloads", 64);
    listing.omit_many("library.Empty", 0);
    listing.omit_many("library.Other", 2);
    assert_eq!(listing.omitted().results, 195);
    assert_eq!(listing.omitted().files, 3);
    assert_eq!(lookups.load(Ordering::Relaxed), 4);
}

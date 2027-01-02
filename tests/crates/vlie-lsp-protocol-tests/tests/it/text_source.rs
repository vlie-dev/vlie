// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_protocol::text_source::TextSource;

/// The names are part of command output, and the editor's text is the one a
/// command reads unless told otherwise.
#[test]
fn a_text_source_has_a_stable_name() {
    assert_eq!(TextSource::Overlay.name(), "overlay");
    assert_eq!(TextSource::Disk.name(), "disk");
    assert_eq!(TextSource::default(), TextSource::Overlay);
}

#[test]
fn text_source_variants_implement_copy_clone_debug_and_equality() {
    let overlay = TextSource::Overlay;
    let copied_overlay = overlay;
    let cloned_overlay = overlay;
    assert_eq!(overlay, copied_overlay);
    assert_eq!(overlay, cloned_overlay);

    let disk = TextSource::Disk;
    let copied_disk = disk;
    assert_eq!(disk, copied_disk);
    assert_ne!(overlay, disk);
    assert_ne!(disk, TextSource::default());

    assert_eq!(format!("{overlay:?}"), "Overlay");
    assert_eq!(format!("{disk:?}"), "Disk");
}

#[test]
fn option_unwrap_or_default_selects_overlay_and_names_remain_distinct() {
    for (input, expected) in [
        (None, "overlay"),
        (Some(TextSource::Disk), "disk"),
        (Some(TextSource::Overlay), "overlay"),
    ] {
        assert_eq!(input.unwrap_or_default().name(), expected);
    }

    for variant in [TextSource::Overlay, TextSource::Disk] {
        let label = match variant {
            TextSource::Overlay => "overlay",
            TextSource::Disk => "disk",
        };
        assert_eq!(variant.name(), label);
        assert!(variant.name().chars().all(|ch| ch.is_ascii_lowercase()));
    }
    assert_ne!(TextSource::Overlay.name(), TextSource::Disk.name());
}

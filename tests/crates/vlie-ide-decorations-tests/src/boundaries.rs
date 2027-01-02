// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{panic::AssertUnwindSafe, sync::Arc};

use rowan::{TextRange, TextSize};
use vlie_core::{Language, MemoBudget};
use vlie_ide_decorations::{
    colors::{ColorForm, color_presentation, document_colors},
    inlay_hints::{HintKinds, inlay_hints, resolve_hint},
    inline_values::inline_values,
    lenses::{LensKind, code_lenses, lens_targets_shared},
    set_memo_capacity,
};
use vlie_salsa::{CallCancellation, Cancelled, TestDb, VlieDatabase};

fn whole(source: &str) -> TextRange {
    TextRange::up_to(TextSize::of(source))
}

#[test]
fn java_packed_color_presentation_writes_a_long_and_round_trips_clamped_channels() {
    let source = "import androidx.compose.ui.graphics.Palette; class A { long swatch = Palette.Color(0x80112233L); }";
    let mut db = TestDb::new();
    db.add_java("package androidx.compose.ui.graphics; public class Palette { public static long Color(long bits) { return bits; } }");
    let file = db.add_java(source).0;
    db.seal_workspace();
    let found = document_colors(db.db(), file);
    assert_eq!(found.len(), 1);
    let color = &found[0];
    assert_eq!(color.form, ColorForm::Packed);
    assert_eq!(
        color.rgba,
        [17.0 / 255.0, 34.0 / 255.0, 51.0 / 255.0, 128.0 / 255.0]
    );
    assert_eq!(&source[color.call], "Palette.Color(0x80112233L)");
    assert_eq!(color.arguments.len(), 1);
    assert_eq!(&source[color.arguments[0].0], "0x80112233L");
    let (range, written, label) =
        color_presentation(db.db(), file, color.call, [1.01, 0.5, -0.5, 0.25]).unwrap();
    assert_eq!(range, color.arguments[0].0);
    assert_eq!(written, "0x40FF8000L");
    assert_eq!(label, "Palette.Color(0x40FF8000L)");
    let mut edited = source.to_owned();
    edited.replace_range(std::ops::Range::<usize>::from(range), &written);
    db.set_file_text(file, &edited);
    let reread = document_colors(db.db(), file);
    assert_eq!(reread.len(), 1);
    assert_eq!(reread[0].rgba, [1.0, 128.0 / 255.0, 0.0, 64.0 / 255.0]);
    assert_eq!(&edited[reread[0].call], label);
}

#[test]
fn compose_float_channels_preserve_argument_order_and_default_alpha() {
    let source = "package androidx.compose.ui.graphics\nclass Color internal constructor(val bits: Boolean)\nfun Color(red: Float, green: Float, blue: Float, alpha: Float = 1f): Color = Color(true)\nval ordered = Color(blue = 0.25f, red = 0.5f, green = 0.75f, alpha = 0.125f)\nval opaque = Color(0.5f, 0.25f, 0f)\nval invalid = Color(0.5f, 2f, 0f)";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let found = document_colors(db.db(), file);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].rgba, [0.5, 0.75, 0.25, 0.125]);
    assert_eq!(found[1].rgba, [0.5, 0.25, 0.0, 1.0]);
    assert_eq!(
        found[0].form,
        ColorForm::Channels {
            alpha_first: false,
            alpha: true,
            float: true
        }
    );
    assert_eq!(
        found[1].form,
        ColorForm::Channels {
            alpha_first: false,
            alpha: false,
            float: true
        }
    );
    assert_eq!(
        found[0]
            .arguments
            .iter()
            .map(|(range, slot)| (&source[*range], *slot))
            .collect::<Vec<_>>(),
        [("0.25f", 2), ("0.5f", 0), ("0.75f", 1), ("0.125f", 3)]
    );
    let (range, written, label) =
        color_presentation(db.db(), file, found[0].call, [0.12345, 0.6789, 1.3, -0.1]).unwrap();
    assert_eq!(
        label,
        "Color(blue = 1f, red = 0.123f, green = 0.679f, alpha = 0f)"
    );
    let (_, _, opaque) =
        color_presentation(db.db(), file, found[1].call, [0.25, 0.5, 0.75, 0.0]).unwrap();
    assert_eq!(opaque, "Color(0.25f, 0.5f, 0.75f)");
    let mut edited = source.to_owned();
    edited.replace_range(std::ops::Range::<usize>::from(range), &written);
    db.set_file_text(file, &edited);
    let reread = document_colors(db.db(), file);
    assert_eq!(
        reread[0].rgba,
        [f64::from(0.123f32), f64::from(0.679f32), 1.0, 0.0]
    );
    assert_eq!(&edited[reread[0].call], label);
}

#[test]
fn decoration_requests_observe_cancellation_even_when_their_answers_are_warm() {
    let source = "import android.graphics.Color; class A {\nint target(int n) { return n; }\nint f() {\nvar local = target(1);\nreturn Color.rgb(local, 0, 0) + Color.rgb(1, 2, 3);\n}\n}";
    let mut db = TestDb::new();
    db.add_java("package android.graphics; public class Color { public static int rgb(int red, int green, int blue) { return 0; } }");
    let file = db.add_java(source).0;
    db.seal_workspace();
    let all = whole(source);
    let stop = TextRange::empty(TextSize::of(
        &source[..source.find("return Color").unwrap()],
    ));
    let colors = document_colors(db.db(), file);
    assert_eq!(colors.len(), 1);
    let color = colors[0].call;
    assert!(color_presentation(db.db(), file, color, [0.5; 4]).is_some());
    assert!(!inline_values(db.db(), file, all, stop).is_empty());
    assert!(!inlay_hints(db.db(), file, all, HintKinds::default()).is_empty());
    let lens = code_lenses(db.db(), file)
        .into_iter()
        .find(|lens| lens.kind == LensKind::References && &source[lens.range] == "target")
        .unwrap();
    assert_eq!(
        lens_targets_shared(db.db(), &lens.symbol, lens.kind).len(),
        1
    );
    let parts = [Some(lens.symbol.clone())];
    assert!(resolve_hint(db.db(), &parts, Language::Java).destinations[0].is_some());

    let cancelled = |name: &str, work: &dyn Fn(&VlieDatabase)| {
        let handle = db.db().clone();
        let cancellation = CallCancellation::default();
        cancellation.attach(&handle);
        cancellation.cancel();
        assert!(
            Cancelled::catch(AssertUnwindSafe(|| work(&handle))).is_err(),
            "{name}"
        );
        cancellation.finish();
    };
    cancelled("document colors", &|db| {
        let _ = document_colors(db, file);
    });
    cancelled("color presentation", &|db| {
        let _ = color_presentation(db, file, color, [0.5; 4]);
    });
    cancelled("inline values", &|db| {
        let _ = inline_values(db, file, all, stop);
    });
    cancelled("inlay hints", &|db| {
        let _ = inlay_hints(db, file, all, HintKinds::default());
    });
    cancelled("hint resolution", &|db| {
        let _ = resolve_hint(db, &parts, Language::Java);
    });
    cancelled("code lenses", &|db| {
        let _ = code_lenses(db, file);
    });
    cancelled("reference lens count", &|db| {
        let _ = lens_targets_shared(db, &lens.symbol, lens.kind);
    });
    assert_eq!(document_colors(db.db(), file), colors);
    assert_eq!(
        lens_targets_shared(db.db(), &lens.symbol, lens.kind).len(),
        1
    );
}

#[test]
fn decoration_memo_budget_evicts_and_restores_body_hints_and_reference_lenses() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let left =
        "class Left { int value(int amount) { return amount; } void f() { var n = value(1); } }";
    let right =
        "class Right { int value(int amount) { return amount; } void f() { var n = value(2); } }";
    let files = [(db.add_java(left).0, left), (db.add_java(right).0, right)];
    db.seal_workspace();
    // An open source outside the workspace advances the revision without
    // changing the tracked inputs of either reference search.
    let other = db.add_java("class Outside { int n = 0; }").0;
    let inputs = files.map(|(file, source)| {
        let lens = code_lenses(db.db(), file)
            .into_iter()
            .find(|lens| lens.kind == LensKind::References && &source[lens.range] == "value")
            .unwrap();
        (file, source, lens)
    });
    let read = |db: &TestDb, index: usize| {
        let (file, source, lens) = &inputs[index];
        (
            inlay_hints(db.db(), *file, whole(source), HintKinds::default()),
            lens_targets_shared(db.db(), &lens.symbol, lens.kind),
        )
    };
    let expected = [read(&db, 0), read(&db, 1)];
    assert!(
        expected
            .iter()
            .all(|(hints, targets)| !hints.is_empty() && targets.len() == 1)
    );
    let change = |db: &mut TestDb, n: u32| {
        db.set_file_text(other, &format!("class Outside {{ int n = {n}; }}"));
        *logs.lock() = Some(Vec::new());
        assert_eq!(read(db, 0), expected[0]);
        assert_eq!(read(db, 1), expected[1]);
        logs.lock().take().unwrap()
    };
    let warm = change(&mut db, 1);
    for query in ["body_hints(", "reference_lens_targets("] {
        assert!(
            !warm.iter().any(|entry| entry.contains(query)),
            "{query}: {warm:?}"
        );
    }
    set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    let _ = read(&db, 1);
    let evicted = change(&mut db, 2);
    for query in ["body_hints(", "reference_lens_targets("] {
        assert!(
            evicted.iter().any(|entry| entry.contains(query)),
            "{query}: {evicted:?}"
        );
    }
    set_memo_capacity(
        db.db_mut(),
        MemoBudget::Restore {
            threads: 2,
            scale: 1,
        },
    );
    let restored = [read(&db, 0), read(&db, 1)];
    let warm = change(&mut db, 3);
    for query in ["body_hints(", "reference_lens_targets("] {
        assert!(
            !warm.iter().any(|entry| entry.contains(query)),
            "{query}: {warm:?}"
        );
    }
    assert!(Arc::ptr_eq(&read(&db, 0).1, &restored[0].1));
    assert!(Arc::ptr_eq(&read(&db, 1).1, &restored[1].1));
}

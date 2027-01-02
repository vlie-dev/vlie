// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_decorations::colors::{ColorForm, color_presentation, document_colors};
use vlie_salsa::TestDb;

// As Compose declares it: the class's own constructor takes a form no
// call here passes, so a `Color(...)` call is one of the functions.
const COMPOSE: &str = "package androidx.compose.ui.graphics\nclass Color internal constructor(val bits: Boolean)\nfun Color(color: Long): Color = Color(true)\nfun Color(red: Int, green: Int, blue: Int, alpha: Int = 255): Color = Color(true)\n";
const ANDROID: &str = "package android.graphics;\npublic class Color {\n  public static int rgb(int r, int g, int b) { return 0; }\n  public static int argb(int a, int r, int g, int b) { return 0; }\n}\n";

/// REQ-9844: a Compose hex call and a channel call give their colors,
/// and a call with a non-constant argument gives none, in Kotlin.
#[test]
fn compose_calls_with_constant_arguments_give_their_colors() {
    // One file, because Kotlin resolves a source top-level function in
    // its own file only (BUG-0827); Compose itself comes from a library.
    let text = format!(
        "{COMPOSE}fun f(n: Int) {{\n    val a = Color(0xFF336699)\n    val b = Color(255, 0, 0)\n    val c = Color(n, 0, 0)\n}}\n"
    );
    let text = text.as_str();
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = document_colors(db.db(), file);
    let calls: Vec<&str> = found
        .iter()
        .map(|c| &text[std::ops::Range::<usize>::from(c.call)])
        .collect();
    assert_eq!(calls, ["Color(0xFF336699)", "Color(255, 0, 0)"]);
    assert_eq!(found[0].form, ColorForm::Packed);
    let blue = found[0].rgba[2];
    assert!((blue - 0x99 as f64 / 255.0).abs() < 1e-9, "{found:?}");
    assert_eq!(found[1].rgba, [1.0, 0.0, 0.0, 1.0]);
}

#[test]
fn compose_unsigned_palette_constants_give_their_colors() {
    let text = format!(
        "{COMPOSE}const val RED = 0xFFFF0000u\nconst val OPAQUE: UInt = 0xFFu shl 24\nval a = Color(RED.toLong())\nval b = Color((OPAQUE or 0xFF0000u).toLong())\n"
    );
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt { fun toLong(): Long = 0L; infix fun or(other: UInt): UInt = this; infix fun shl(bits: Int): UInt = this }");
    let (file, _) = db.add_kotlin(&text);
    db.seal_workspace();
    let found = document_colors(db.db(), file);
    let calls: Vec<_> = found
        .iter()
        .map(|c| &text[std::ops::Range::<usize>::from(c.call)])
        .collect();
    assert_eq!(
        calls,
        [
            "Color(RED.toLong())",
            "Color((OPAQUE or 0xFF0000u).toLong())"
        ]
    );
    assert!(found.iter().all(|c| c.rgba == [1.0, 0.0, 0.0, 1.0]));
}

#[test]
fn compiled_unsigned_palette_keeps_kotlin_width_and_java_storage() {
    // Compiled from UnsignedPalette.kt with kotlinc 2.4.20.
    let bytes = include_bytes!("../../vlie-ide-tests/tests/fixtures/unsigned-palette.jar");
    let mut reader = vlie_test_mocks::MemoryBinaryArchiveReader::default();
    let jar = reader.insert_archive("virtual/unsigned-palette.jar".into(), bytes);
    let mut db = TestDb::new();
    reader.install(db.db_mut(), vec![jar]);
    db.add_kotlin(
        "package kotlin
            class UByte { fun toInt(): Int = 0 }
            class UShort { fun toInt(): Int = 0 }
            class UInt {
                infix fun shr(bits: Int): UInt = this
                infix fun or(other: UInt): UInt = this
                fun toLong(): Long = 0L
            }
            class ULong {
                infix fun shr(bits: Int): ULong = this
                infix fun and(other: ULong): ULong = this
                fun toLong(): Long = 0L
            }",
    );
    let (package, compose) = COMPOSE.split_once('\n').unwrap();
    let kotlin = db
        .add_kotlin(&format!(
            "{package}
             import palette.RED8
             import palette.RED16
             import palette.RED32
             import palette.RED64
             import palette.Swatches
             {compose}val shifted = Color((RED32 shr 8).toLong())
             val combined = Color((RED32 or 0xffu).toLong())
             val channels = Color(RED8.toInt(), RED16.toInt() / 256, 0)
             val wide = Color((RED64 shr 32).toLong())
             val nested = Color((Swatches.MAGENTA or 0xff000000u).toLong())
             val companion = Color((Swatches.Companion.MAGENTA or 0xff000000u).toLong())
             val operators = Color((3uL and (1u or 2u)).toLong())"
        ))
        .0;
    db.add_java(ANDROID);
    let java = db
        .add_java(
            "import android.graphics.Color;
             import palette.UnsignedPaletteKt;
             class Use {
                 int value = Color.argb(UnsignedPaletteKt.RED64 < 0 ? 128 : 0,
                     -UnsignedPaletteKt.RED8,
                     -UnsignedPaletteKt.RED16 / 256, UnsignedPaletteKt.RED32 >>> 24);
             }",
        )
        .0;
    db.seal_workspace();
    let colors = |file| {
        document_colors(db.db(), file)
            .into_iter()
            .map(|color| color.rgba)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        colors(kotlin),
        [
            [1.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 1.0, 1.0],
            [1.0, 1.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, 128.0 / 255.0],
            [1.0, 0.0, 1.0, 1.0],
            [1.0, 0.0, 1.0, 1.0],
            [0.0, 0.0, 3.0 / 255.0, 0.0],
        ]
    );
    assert_eq!(
        colors(java),
        [[1.0 / 255.0, 1.0 / 255.0, 1.0, 128.0 / 255.0]]
    );
}

/// REQ-9844, REQ-9845: Android's `argb` gives its color in Java, and a
/// picked color is written back in the call's own form.
#[test]
fn android_argb_gives_its_color_and_keeps_its_form() {
    let text = "import android.graphics.Color;\nclass A {\n  static final int ALPHA = 128;\n  int c = 0;\n  int f() { return Color.argb(ALPHA, 255, 0, 0); }\n}\n";
    let mut db = TestDb::new();
    db.add_java(ANDROID);
    let file = db.add_java(text).0;
    db.seal_workspace();
    let found = document_colors(db.db(), file);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!((found[0].rgba[3] - 128.0 / 255.0).abs() < 1e-9);
    let (_, arguments, label) =
        color_presentation(db.db(), file, found[0].call, [0.0, 0.0, 1.0, 1.0]).unwrap();
    assert_eq!(arguments, "255, 0, 0, 255");
    assert_eq!(label, "Color.argb(255, 0, 0, 255)");
}

#[test]
fn compose_palette_initializers_fold_constants_and_named_channels() {
    let text = format!(
        "{COMPOSE}fun Color(color: Int): Color = Color(true)\nconst val HALF = 120 + 7\nval packed = Color(0xFF112233.toInt())\nobject Palette {{ val named = Color(blue = 0, red = HALF * 2, green = 255) }}\n"
    );
    let mut db = TestDb::new();
    let file = db.add_kotlin(&text).0;
    db.seal_workspace();
    let colors = document_colors(db.db(), file);
    assert_eq!(colors.len(), 2, "{colors:?}");
    assert_eq!(
        colors[0].rgba,
        [17.0 / 255.0, 34.0 / 255.0, 51.0 / 255.0, 1.0]
    );
    assert_eq!(colors[1].rgba, [254.0 / 255.0, 1.0, 0.0, 1.0]);
    let (_, _, label) =
        color_presentation(db.db(), file, colors[1].call, [1.0, 0.0, 0.0, 1.0]).unwrap();
    assert_eq!(label, "Color(blue = 0, red = 255, green = 0)");
}

/// REQ-9845: a picked color changes the values alone, so the names, the
/// comments and the layout of the arguments stay.
#[test]
fn a_presentation_keeps_what_stands_between_the_arguments() {
    let written = "Color(\n    /* red */ 1,\n    alpha = 9, // see-through\n    \
                       green = 2, blue = (3),\n)";
    let text = format!("{COMPOSE}val a = {written}\n");
    let mut db = TestDb::new();
    let file = db.add_kotlin(&text).0;
    db.seal_workspace();
    let colors = document_colors(db.db(), file);
    assert_eq!(colors.len(), 1, "{colors:?}");
    let (range, new_text, label) =
        color_presentation(db.db(), file, colors[0].call, [1.0, 0.0, 0.2, 0.4]).unwrap();
    let expected = "Color(\n    /* red */ 255,\n    alpha = 102, // see-through\n    \
                        green = 0, blue = (51),\n)";
    assert_eq!(label, expected);
    let mut edited = text;
    edited.replace_range(std::ops::Range::<usize>::from(range), &new_text);
    assert_eq!(edited, format!("{COMPOSE}val a = {expected}\n"));
}

#[test]
fn java_widens_integer_arguments_to_float_channels() {
    let mut db = TestDb::new();
    db.add_java("package android.graphics; public class Color { public static int rgb(float r, float g, float b) { return 0; } }");
    let file = db
        .add_java("import android.graphics.Color; class A { int c = Color.rgb(1, 0.5f, 0); }")
        .0;
    db.seal_workspace();
    assert_eq!(document_colors(db.db(), file)[0].rgba, [1.0, 0.5, 0.0, 1.0]);
}

/// REQ-9845: a packed Kotlin call is written back as a hex value.
#[test]
fn a_packed_call_is_written_back_as_hex() {
    let text = format!("{COMPOSE}fun f() {{ val a = Color(0xFF336699) }}\n");
    let mut db = TestDb::new();
    let file = db.add_kotlin(&text).0;
    db.seal_workspace();
    let color = &document_colors(db.db(), file)[0];
    let (_, arguments, _) =
        color_presentation(db.db(), file, color.call, [1.0, 0.0, 0.0, 1.0]).unwrap();
    assert_eq!(arguments, "0xFFFF0000");
}

#[test]
fn invalid_channel_values_and_unrelated_color_functions_are_not_reported() {
    let mut db = TestDb::new();
    db.add_java(ANDROID);
    let text = "import android.graphics.Color; class A {\n int f(int variable) {\n Color.rgb(-1, 0, 0); Color.rgb(256, 0, 0);\n Color.rgb(variable, 0, 0); Color.argb(0, 255, 0, 255);\n Other.rgb(255, 0, 0); return Color.rgb(0, 255, 0);\n } } class Other { static int rgb(int r, int g, int b) { return 0; } }";
    let file = db.add_java(text).0;
    db.seal_workspace();
    let found = document_colors(db.db(), file);
    assert_eq!(
        found.iter().map(|c| &text[c.call]).collect::<Vec<_>>(),
        ["Color.argb(0, 255, 0, 255)", "Color.rgb(0, 255, 0)"]
    );
    assert_eq!(found[0].rgba, [1.0, 0.0, 1.0, 0.0]);
    assert_eq!(found[1].rgba, [0.0, 1.0, 0.0, 1.0]);
    let (_, values, label) =
        color_presentation(db.db(), file, found[1].call, [-1.0, 1.1, 0.5, 0.25]).unwrap();
    assert_eq!(values, "0, 255, 128");
    assert_eq!(label, "Color.rgb(0, 255, 128)");
    let wrong = rowan::TextRange::new(
        found[1].call.start(),
        found[1].call.end() - rowan::TextSize::from(1),
    );
    assert!(color_presentation(db.db(), file, wrong, [1.0; 4]).is_none());
}

#[test]
fn nonfinite_channels_cannot_produce_a_source_edit() {
    let mut db = TestDb::new();
    db.add_java("package android.graphics; public class Color { public static int rgb(float r, float g, float b) { return 0; } }");
    let text = "import android.graphics.Color; class A { int f() { return Color.rgb(0.5f, 0.0f, 1.0f); } }";
    let file = db.add_java(text).0;
    db.seal_workspace();
    let found = document_colors(db.db(), file);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rgba, [0.5, 0.0, 1.0, 1.0]);
    let call = found[0].call;
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(color_presentation(db.db(), file, call, [invalid, 0.0, 0.0, 1.0]).is_none());
    }
    let (_, values, _) = color_presentation(db.db(), file, call, [0.12345, 0.0, 1.0, 1.0]).unwrap();
    assert_eq!(values, "0.123f, 0f, 1f");
}

#[test]
fn interleaved_kotlin_class_initializers_report_each_color_once() {
    let text = format!(
        "{COMPOSE}class Palette {{\nval first = Color(1, 0, 0)\nfun sample() = Color(0, 2, 0)\nval last = Color(0, 0, 3)\n}}"
    );
    let mut db = TestDb::new();
    let file = db.add_kotlin(&text).0;
    db.seal_workspace();
    let found = document_colors(db.db(), file);
    assert_eq!(
        found
            .iter()
            .map(|color| &text[color.call])
            .collect::<Vec<_>>(),
        ["Color(1, 0, 0)", "Color(0, 2, 0)", "Color(0, 0, 3)"]
    );
    for (color, rgba) in found.iter().zip([
        [1.0 / 255.0, 0.0, 0.0, 1.0],
        [0.0, 2.0 / 255.0, 0.0, 1.0],
        [0.0, 0.0, 3.0 / 255.0, 1.0],
    ]) {
        assert_eq!(color.rgba, rgba);
        let (edit, arguments, label) =
            color_presentation(db.db(), file, color.call, [0.0, 1.0, 1.0, 1.0]).unwrap();
        assert_eq!(arguments, "0, 255, 255");
        assert_eq!(label, "Color(0, 255, 255)");
        assert!(color.call.contains_range(edit));
    }
}

#[test]
fn java_widens_byte_short_and_char_constant_channels_inside_a_local_class() {
    let source = "import android.graphics.Color; class A { void f() { class Local { int swatch = Color.rgb((byte) 7, (short) 16, 'A'); } } }";
    let mut db = TestDb::new();
    db.add_java(ANDROID);
    let file = db.add_java(source).0;
    db.seal_workspace();
    let found = document_colors(db.db(), file);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        &source[found[0].call],
        "Color.rgb((byte) 7, (short) 16, 'A')"
    );
    assert_eq!(
        found[0].rgba,
        [7.0 / 255.0, 16.0 / 255.0, 65.0 / 255.0, 1.0]
    );
}

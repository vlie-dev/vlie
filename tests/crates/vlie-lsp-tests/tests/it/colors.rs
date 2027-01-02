// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::task::Poll;

use async_lsp::AnyRequest;
use serde_json::{Value, json};
use tower::Service as _;
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_lsp_tests::state::{closed_client, seed_in_memory_workspace};
use vlie_salsa::AvailabilityLevel;

const ANDROID_COLOR_JAVA: &str = "\
package android.graphics;
public class Color {
    public static int rgb(int r, int g, int b) { return 0; }
    public static int rgb(float r, float g, float b) { return 0; }
    public static int argb(int a, int r, int g, int b) { return 0; }
    public static int argb(float a, float r, float g, float b) { return 0; }
    public static int argb(long packed) { return 0; }
}
";

const GRAPHICS_HEADER_KT: &str = "\
package androidx.compose.ui.graphics
class Color internal constructor(val bits: Boolean)
fun Color(color: Long): Color = Color(true)
fun Color(red: Int, green: Int, blue: Int, alpha: Int = 255): Color = Color(true)
fun Color(red: Float, green: Float, blue: Float, alpha: Float = 1f): Color = Color(true)
";

fn color_router(
    root: &Path,
    files: &[(&str, &str)],
    level: AvailabilityLevel,
) -> Router<ServerState> {
    let mut router = vlie_lsp::router(closed_client());
    seed_in_memory_workspace(router.state_mut(), root, files, level);
    router
}

async fn call(router: &mut Router<ServerState>, method: &str, params: Value) -> Value {
    let req: AnyRequest = serde_json::from_value(json!({
        "id": 1,
        "method": method,
        "params": params,
    }))
    .unwrap();
    std::future::poll_fn(|cx| match router.poll_ready(cx) {
        Poll::Ready(ready) => Poll::Ready(ready),
        Poll::Pending => Poll::Pending,
    })
    .await
    .unwrap();
    router.call(req).await.unwrap()
}

fn approx(actual: &Value, expected: f64) {
    let found = actual.as_f64().expect("numeric color channel");
    assert!(
        (found - expected).abs() < 1e-3,
        "expected {expected}, got {found}"
    );
}

#[tokio::test]
async fn java_document_colors_and_presentations_cover_rgb_float_alpha_and_hex() {
    let root = Path::new("/virtual/colors-java");
    let java_source = "\
import android.graphics.Color;
class Swatches {
    int solid = Color.rgb(255, 128, 0);
    int floats = Color.rgb(0.25f, 0.5f, 1.0f);
    int translucent = Color.argb(128, 51, 102, 153);
    int packed = Color.argb(0x80112233L);
    int dynamic(int r) { return Color.rgb(r, 0, 0); }
}
";
    let java_uri = uri::from_path(&root.join("Swatches.java"));

    let mut router = color_router(
        root,
        &[
            ("android/graphics/Color.java", ANDROID_COLOR_JAVA),
            ("Swatches.java", java_source),
        ],
        AvailabilityLevel::FullSemantic,
    );
    let colors = call(
        &mut router,
        "textDocument/documentColor",
        json!({"textDocument": {"uri": java_uri.0}}),
    )
    .await;
    let list = colors.as_array().unwrap();
    assert_eq!(list.len(), 4, "{colors}");

    approx(&list[0]["color"]["red"], 1.0);
    approx(&list[0]["color"]["green"], 128.0 / 255.0);
    approx(&list[0]["color"]["blue"], 0.0);
    approx(&list[0]["color"]["alpha"], 1.0);

    approx(&list[1]["color"]["red"], 0.25);
    approx(&list[1]["color"]["green"], 0.5);
    approx(&list[1]["color"]["blue"], 1.0);
    approx(&list[1]["color"]["alpha"], 1.0);

    approx(&list[2]["color"]["alpha"], 128.0 / 255.0);
    approx(&list[2]["color"]["red"], 51.0 / 255.0);
    approx(&list[3]["color"]["alpha"], 128.0 / 255.0);

    let picked = json!({"red": 0.0, "green": 0.5, "blue": 1.0, "alpha": 1.0});

    // Forward range and reversed range on `Color.argb(128, 51, 102, 153)` produce the same edit.
    let forward_range = list[2]["range"].clone();
    let reversed_range = json!({
        "start": forward_range["end"],
        "end": forward_range["start"],
    });
    for range in [forward_range, reversed_range] {
        let pres = call(
            &mut router,
            "textDocument/colorPresentation",
            json!({
                "textDocument": {"uri": java_uri.0},
                "color": picked,
                "range": range,
            }),
        )
        .await;
        let items = pres.as_array().unwrap();
        assert_eq!(items.len(), 1, "{pres}");
        assert_eq!(items[0]["label"], "Color.argb(255, 0, 128, 255)");
        assert_eq!(items[0]["textEdit"]["newText"], "255, 0, 128, 255");
        assert!(items[0].get("additionalTextEdits").is_none());
    }

    // Float channels keep float formatting; packed long keeps `0x...L` suffix in Java.
    let float_pres = call(
        &mut router,
        "textDocument/colorPresentation",
        json!({
            "textDocument": {"uri": java_uri.0},
            "color": {"red": 0.5, "green": 0.25, "blue": 1.0, "alpha": 1.0},
            "range": list[1]["range"],
        }),
    )
    .await;
    assert_eq!(float_pres[0]["label"], "Color.rgb(0.5f, 0.25f, 1f)");

    let hex_pres = call(
        &mut router,
        "textDocument/colorPresentation",
        json!({
            "textDocument": {"uri": java_uri.0},
            "color": {"red": 1.0, "green": 0.0, "blue": 0.0, "alpha": 1.0},
            "range": list[3]["range"],
        }),
    )
    .await;
    assert_eq!(hex_pres[0]["textEdit"]["newText"], "0xFFFF0000L");
}

#[tokio::test]
async fn kotlin_document_colors_and_presentations_preserve_form_and_alpha() {
    let root = Path::new("/virtual/colors-kotlin");
    let kt_source = format!(
        "{GRAPHICS_HEADER_KT}\
fun palette(dynamic: Int) {{
    val hex = Color(0x80336699)
    val named = Color(blue = 128, red = 255, green = 0, alpha = 64)
    val floats = Color(0.2f, 0.4f, 0.6f, 0.8f)
    val ignored = Color(dynamic, 0, 0)
}}
"
    );
    let kt_uri = uri::from_path(&root.join("Palette.kt"));

    let mut router = color_router(
        root,
        &[("Palette.kt", &kt_source)],
        AvailabilityLevel::FullSemantic,
    );
    let colors = call(
        &mut router,
        "textDocument/documentColor",
        json!({"textDocument": {"uri": kt_uri.0}}),
    )
    .await;
    let list = colors.as_array().unwrap();
    assert_eq!(list.len(), 3, "{colors}");

    approx(&list[0]["color"]["alpha"], 128.0 / 255.0);
    approx(&list[0]["color"]["red"], 51.0 / 255.0);
    approx(&list[1]["color"]["red"], 1.0);
    approx(&list[1]["color"]["blue"], 128.0 / 255.0);
    approx(&list[1]["color"]["alpha"], 64.0 / 255.0);
    approx(&list[2]["color"]["alpha"], 0.8);

    let hex_pres = call(
        &mut router,
        "textDocument/colorPresentation",
        json!({
            "textDocument": {"uri": kt_uri.0},
            "color": {"red": 1.0, "green": 0.0, "blue": 0.0, "alpha": 1.0},
            "range": list[0]["range"],
        }),
    )
    .await;
    assert_eq!(hex_pres[0]["textEdit"]["newText"], "0xFFFF0000");

    let named_pres = call(
        &mut router,
        "textDocument/colorPresentation",
        json!({
            "textDocument": {"uri": kt_uri.0},
            "color": {"red": 0.0, "green": 1.0, "blue": 1.0, "alpha": 1.0},
            "range": list[1]["range"],
        }),
    )
    .await;
    assert_eq!(
        named_pres[0]["label"],
        "Color(blue = 255, red = 0, green = 255, alpha = 255)"
    );
}

#[tokio::test]
async fn clean_missing_unmatched_and_lexical_documents_return_empty_colors() {
    let root = Path::new("/virtual/colors-empty");
    let clean_java = root.join("Clean.java");
    let clean_kt = root.join("Clean.kt");
    let files = [
        ("Clean.java", "class Clean { int x = 42; }\n"),
        ("Clean.kt", "fun clean(): Int = 42\n"),
    ];

    let mut router = color_router(root, &files, AvailabilityLevel::FullSemantic);
    let empty_range = json!({
        "start": {"line": 0, "character": 0},
        "end": {"line": 0, "character": 5},
    });
    let picked = json!({"red": 1.0, "green": 0.0, "blue": 0.0, "alpha": 1.0});

    for target in [
        uri::from_path(&clean_java).0,
        uri::from_path(&clean_kt).0,
        "file:///nonexistent/Missing.java".to_owned(),
        "vlie-lib:///0123456789abcdef0123456789abcdef/p/Missing.class".to_owned(),
    ] {
        let colors = call(
            &mut router,
            "textDocument/documentColor",
            json!({"textDocument": {"uri": target}}),
        )
        .await;
        assert_eq!(colors, json!([]), "{target}");

        let pres = call(
            &mut router,
            "textDocument/colorPresentation",
            json!({
                "textDocument": {"uri": target},
                "color": picked,
                "range": empty_range,
            }),
        )
        .await;
        assert_eq!(pres, json!([]), "{target}");
    }

    // At Lexical availability, handlers short-circuit to empty `[]`.
    let mut lexical = color_router(root, &files, AvailabilityLevel::Lexical);
    let colors = call(
        &mut lexical,
        "textDocument/documentColor",
        json!({"textDocument": {"uri": uri::from_path(&clean_java).0}}),
    )
    .await;
    assert_eq!(colors, json!([]));
}

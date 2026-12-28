//! verdict: kotlinc 2.4.20 reject h=fccd7fc17534b2de UNRESOLVED_REFERENCE@20:22 ARGUMENT_TYPE_MISMATCH@23:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: a/text/Viewer.kt =====
package a.text

class Viewer {
    fun hide() {}
}

fun Viewer.apply(doc: CharSequence) {}

// ===== file: a/ui/Use.kt =====
package a.ui

import a.text.Viewer
import a.text.apply

fun use() {
    Viewer().apply { missing() }
    //               ^ K06004 unresolved-in-default-import-lambda
    Viewer().apply("doc")
    Viewer().apply(1)
//  ^ K11003 inapplicable-explicit-and-default-import
}

//! tests: K06011 explicit-import-extension-falls-back-to-default-import
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9ca11aca6e4f3b57
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: a/text/Viewer.kt =====
package a.text

import java.io.Serializable

class Viewer {
    fun hide() {}
}

fun Viewer.apply(doc: CharSequence) {}
fun Viewer.let(marker: Serializable) {}
fun Viewer.also(tag: String, block: (Viewer) -> Unit): Viewer = this
fun Viewer.configure(code: Int, block: (Int) -> Unit) {}

// ===== file: a/extra/Extra.kt =====
package a.extra

fun <T> T.configure(name: String, block: (String) -> Unit): T {
    block(name)
    return this
}

// ===== file: a/ui/Use.kt =====
package a.ui

import a.extra.*
import a.text.Viewer
import a.text.also
import a.text.apply
import a.text.configure
import a.text.let

fun use() {
    val viewer: Viewer = Viewer().apply { hide() }
    viewer.apply("doc")
    val unit: Unit = viewer.let { it.hide() }
    viewer.let("marker")
    val kept: Viewer = viewer.also { it.hide() }
    viewer.also("tag") { it.hide() }
    val configured: Viewer = viewer.configure("name") { val len: Int = it.length }
    viewer.configure(1) { val next: Int = it + 1 }
    val checkUnit: Unit = unit
    val checkKept: Viewer = kept
    val checkConfigured: Viewer = configured
}

fun Viewer.useImplicit() {
    val configured: Viewer = configure("name") { val len: Int = it.length }
    configure(1) { val next: Int = it + 1 }
    val checkConfigured: Viewer = configured
}

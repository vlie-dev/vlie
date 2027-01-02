//! tests: K06008 expect-actual-callable-identity
//! from: openrndr/openrndr/TestDrawContour.kt:9
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=b66b939299769817
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: p/Builder.kt =====
// MODULE: commonMain ->
package p

class Builder
expect fun launch(build: Builder.() -> Unit)
expect fun launch(times: Int = 1): Int
expect var count: Int
expect fun Builder.move(distance: Int): Int

// ===== file: p/Builder.jvm.kt =====
// MODULE: jvmMain -> refines:commonMain
package p

actual fun launch(build: Builder.() -> Unit) { Builder().build() }
actual fun launch(times: Int): Int = times
fun launch(name: String): String = name
actual var count: Int = 1
actual fun Builder.move(distance: Int): Int = distance

// ===== file: app/Client.kt =====
// MODULE: client -> jvmMain, commonMain
package app

import p.launch
import p.count
import p.move

fun use() {
    launch { move(count) }
    val explicit: Int = launch(2)
    val defaulted: Int = launch()
    val distinct: String = launch("name")
    val qualified: Int = p.launch(3)
}

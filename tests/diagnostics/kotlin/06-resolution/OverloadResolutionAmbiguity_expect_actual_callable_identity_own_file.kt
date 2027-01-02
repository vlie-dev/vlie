//! tests: K06008 expect-actual-callable-identity
//! varies: the platform implementation's own file and a writable actual property
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=99dab88bdbd827b7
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
actual var count: Int = 1
actual fun Builder.move(distance: Int): Int = distance

fun ownFile(): Int {
    launch { move(count) }
    count = 2
    return launch()
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Kotlin/JS 2.4.20 accepts this overload pair in a metadata klib.
// Compile with kotlinc-js -Xir-produce-klib-file -ir-output-dir . -ir-output-name metadata
// and -libraries pointing to the matching kotlin-stdlib-js.klib.
package p

fun choose(x: List<Int>): Int = x.size
fun choose(x: List<String>): Int = x.size

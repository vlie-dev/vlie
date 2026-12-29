// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: lib/Box.kt =====
// MODULE: :lib ->
package lib

class Box(val name: String?)

val current: String? = null
// ===== file: app/Use.kt =====
// MODULE: :app -> :lib
import lib.Box
import lib.current

fun member(box: Box): Int {
    if (box.name != null) return box.name.length
                              // ^^^^^^^^ K17007 source-module
    return 0
}

fun topLevel(): Int {
    if (current != null) return current.length
                             // ^^^^^^^ K17007 source-module
    return 0
}

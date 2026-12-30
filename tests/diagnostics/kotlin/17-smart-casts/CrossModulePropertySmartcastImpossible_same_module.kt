//! tests: K17007 same-module
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: lib/Box.kt =====
package lib

class Box(val name: String?)

val current: String? = null
// ===== file: app/Use.kt =====
import lib.Box
import lib.current

fun member(box: Box): Int = if (box.name != null) box.name.length else 0

fun topLevel(): Int = if (current != null) current.length else 0

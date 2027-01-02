//! tests: K50001 shadowed-name
//! varies: the shadowed names are template entries
//! verdict: kotlinc 2.5.0 accept h=ec4707dc59870ecc
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: lib/Lib.kt =====
package lib

val count: Int = 1

val title: String = ""

val total: Int = 2

// ===== file: app/Use.kt =====
package app

import lib.count
//~^ K50001
import lib.title
//~^ K50001
import lib.total

class Page(val title: String) {
    fun header(): String = "= $title ="
}

fun shadowed(count: Int): String = "$count items"

fun imported(): String = "$total items"

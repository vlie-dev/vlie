//! tests: K50001 shadowed-name
//! varies: the names are members read through a safe call
//! verdict: kotlinc 2.5.0 accept h=8d9de292324b6195
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: lib/Lib.kt =====
package lib

class Page(val title: String) {
    fun render(): String = title
}

val title: String = ""

fun render(): String = ""

val Page.size: Int get() = title.length

fun Page.print(): String = title

// ===== file: app/Use.kt =====
package app

import lib.Page
import lib.print
import lib.render
//~^ K50001
import lib.size
import lib.title
//~^ K50001

fun members(page: Page?): String? = page?.title ?: page?.render()

fun extensions(page: Page?): Int? = page?.size ?: page?.print()?.length

//! tests: K06008 duplicate-import-paths
//! expect: none
//! from: JunkFood02/Seal/AnimatedComposable.kt:53
//! verdict: kotlinc 2.5.0 accept h=facee69f9f574675
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: api/Routes.kt =====
package api

class Host
class Screen
class Entry
fun Host.route(name: String, arguments: List<String>, links: List<String>, content: Screen.(Entry) -> Unit) {
    Screen().content(Entry())
}
fun Int.motion(distance: Int): Int = this + distance
val offset: Int = 1
class Ticket(val number: Int)

// ===== file: app/Client.kt =====
package app

import api.*
import api.*
import api.route
import api.route

fun Host.navigate(name: String, arguments: List<String>, links: List<String>, content: Screen.(Entry) -> Unit) {
    route(name, arguments, links, content)
    val position: Int = 2.motion(offset)
    val ticket: Ticket = Ticket(position)
}

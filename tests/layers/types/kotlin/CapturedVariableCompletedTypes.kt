// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun pick(p: String?, c: Boolean) = run {
    var x: String? = p
    val o = object { fun clear() { x = null } }
    o.clear()
    if (x == null) return@run "a"
    val copy = if (c) x else "z"
    copy
}
fun nullableCaller(p: String?): Int = pick(p, true).length

fun wider(p: Any, c: Boolean) = run {
    var x: Any = p
    val o = object { fun clear() { x = 1 } }
    o.clear()
    if (x !is String) return@run "a"
    val copy = if (c) x else "z"
    copy
}
fun widerCaller(p: Any): Int = wider(p, true).length

fun preserved(p: Int?) = run {
    var x: Int? = p
    x = 2
    val change = { x = 1 }
    change()
    x
}
fun preservingCaller(p: Int?): Int = preserved(p).inc()

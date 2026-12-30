//! verdict: kotlinc 2.5.0 reject h=4f1259ff9a9c68e2 SMARTCAST_IMPOSSIBLE@10:29 SMARTCAST_IMPOSSIBLE@20:29
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A property is no more stable than the local it is read through.
class Box(val v: Int?)

fun typedReceiver(b: Box): Int {
    var x: Box = b
    val c = { x = Box(1) }
    if (x.v != null) return x.v.inc() //~ K17005 unstable-receiver
    c()
    return 0
}

fun sourceOfTheReceiver(b0: Box): Int {
    var b = b0
    b = Box(2)
    val x = b
    val c = { b = Box(1) }
    if (x.v != null) return x.v.inc() //~ K17005 unstable-receiver
    c()
    return 0
}

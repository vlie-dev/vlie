//! verdict: kotlinc 2.4.20 reject h=c874405c087b20bd SMARTCAST_IMPOSSIBLE@11:36
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
interface HasName {
    val name: String?
}

class Forwarding(inner: HasName) : HasName by inner

fun length(value: Forwarding): Int {
    if (value.name != null) return value.name.length
                                // ^^^^^^^^^^ K17003 class-delegation
    return 0
}

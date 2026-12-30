// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Holder(val fixed: Int) {
    val value = 0

    fun reset() {
        value = 1 //~ K21002 member-val
        this.fixed = 1 //~ K21002 member-val
    }
}

object Registry {
    val size = 0
}

fun write(h: Holder) {
    h.value = 2 //~ K21002 member-val
    h.fixed += 1 //~ K21002 member-val
    h.value++ //~ K21002 member-val
    Registry.size = 1 //~ K21002 member-val
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun captured(p: Int) {
    val x = 1
    run { x = 2 } //~ K21002 captured-val
    fun reset() {
        p = 0 //~ K21002 captured-val
    }
    reset()
}

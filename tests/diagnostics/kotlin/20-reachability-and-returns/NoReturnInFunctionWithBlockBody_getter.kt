// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
val size: Int
    get() {
    } //~ K20001 getter

class Box {
    val name: String
        get() {
        } //~ K20001 getter

    var count = 0
        get() {
            return field
        }
}

fun make() = object {
    val id: Int
        get() {
        } //~ K20001 getter
}

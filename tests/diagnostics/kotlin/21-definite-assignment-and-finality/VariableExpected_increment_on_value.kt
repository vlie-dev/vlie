// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun value(): Int = 0

fun increments() {
    value()++ //~ K21003 increment-on-value
    ++value() //~ K21003 increment-on-value
    1++ //~ K21003 increment-on-value
}

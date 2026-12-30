// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun only(list: List<Int>) { list[1 2] } //~ K01002 index-second-value
fun last(map: Map<Int, Int>) { map[1 "s" 2] } //~ K01002 index-second-value

fun independent() { val x: Int = "" } //~ K08001

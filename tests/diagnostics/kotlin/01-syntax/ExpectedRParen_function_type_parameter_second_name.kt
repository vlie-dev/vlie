// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun last(f: (Int String) -> Unit) {} //~ K01001 function-type-parameter-second-name
fun first(f: (Int String, Int) -> Unit) {} //~ K01001 function-type-parameter-second-name

fun independent() { val x: Int = "" } //~ K08001

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun <T> function() where T : Any String {} //~ K01047
class Holder<T, U> where T : Any String, U : Any //~ K01047

fun independent() { val x: Int = "" } //~ K08001

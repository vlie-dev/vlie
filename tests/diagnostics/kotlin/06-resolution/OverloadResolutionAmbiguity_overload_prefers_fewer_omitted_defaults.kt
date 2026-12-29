//! tests: K06008 overload-prefers-fewer-omitted-defaults
//! verdict: kotlinc 2.4.20 accept h=da69a2d188709e5c
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun choose(value: String, extra: Int = 0): Int = value.length + extra
fun choose(value: String): String = value

val selected: String = choose("x")
val decoded: String = byteArrayOf(1).decodeToString()
val hex: String = byteArrayOf(1).toHexString()

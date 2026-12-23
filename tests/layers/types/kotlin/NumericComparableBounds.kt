// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun <T : Comparable<T>> one(value: T): T = value

fun intLiteral() = one(1)
fun longLiteral() = one(1L)

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

@file:JvmName("AssertionsKt")
@file:JvmMultifileClass
package lib.multifile

interface Left
interface Right
class Both : Left, Right

fun pick(x: Left): Int = 1

fun pick(x: Right): Int = 2

fun describe(x: Int): String = "int"

fun describe(x: String): String = "string"

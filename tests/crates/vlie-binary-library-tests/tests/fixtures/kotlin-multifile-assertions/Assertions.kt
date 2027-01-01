// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

@file:JvmName("AssertionsKt")
@file:JvmMultifileClass
package lib.multifile

fun <T> assertEquals(expected: T, actual: T, message: String? = null) {}

fun assertNull(actual: Any?, message: String? = null) {}

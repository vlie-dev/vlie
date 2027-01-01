// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

@file:JvmName("FlowKt")
@file:JvmMultifileClass
package lib.multifile

interface Flow<out T>

fun <T> emptyFlow(): Flow<T> = object : Flow<T> {}

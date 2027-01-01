// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The source of tests/fixtures/kotlin-multifile-overloads.jar, compiled with
// `kotlinc Builders.kt Constants.kt -module-name flow-overloads -d ../kotlin-multifile-overloads.jar`.
@file:JvmMultifileClass
@file:JvmName("FlowKt")
package lib.flow

const val FIRST: Int = 7

interface Flow<out T>

fun <T> flowOf(vararg elements: T): Flow<T> = throw UnsupportedOperationException()

fun <T> flowOf(value: T): Flow<T> = throw UnsupportedOperationException()

interface Left
interface Right
class Both : Left, Right

fun pick(x: Left): Int = 1

fun pick(x: Right): Int = 2

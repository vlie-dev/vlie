// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
@file:JvmName("Lists")
@file:JvmMultifileClass
package fixture.collections

fun listOf(): List<Int> = emptyList()
fun <T> listOf(element: T): List<T> = kotlin.collections.listOf(element)

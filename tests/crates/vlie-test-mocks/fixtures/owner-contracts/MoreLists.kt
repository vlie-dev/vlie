// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
@file:JvmName("Lists")
@file:JvmMultifileClass
package fixture.collections

fun <T> listOf(vararg elements: T): List<T> = elements.toList()

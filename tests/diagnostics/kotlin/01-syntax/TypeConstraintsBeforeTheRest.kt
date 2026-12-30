//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
annotation class Ann
val <T> List<T>.delegated: String where T : Any by lazy { "" }
val <T> T.annotated: Int where T : Any @Ann get() = 1
val <T> T.modified: Int where T : Any inline get() = 1
interface First<T> where T : Any class Second
interface Third<T> where T : Any private class Fourth

val use: String = listOf(1).delegated

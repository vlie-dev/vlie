//! tests: K06008 vararg-and-fixed-generic-overload-arities
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9095228c3141edee
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Box<out T>

fun <T> boxOf(vararg elements: T): Box<T> = throw UnsupportedOperationException()
fun <T> boxOf(value: T): Box<T> = throw UnsupportedOperationException()

fun single(): Box<Int> = boxOf(1)
fun many(): Box<Int> = boxOf(1, 2)
fun empty(): Box<Int> = boxOf<Int>()

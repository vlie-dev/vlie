// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
@file:JvmName("Arrays")
@file:JvmMultifileClass
package fixture.collections

val <T> Array<T>.lastIndex: Int get() = size - 1
val BooleanArray.lastIndex: Int get() = size - 1
val ByteArray.lastIndex: Int get() = size - 1
val CharArray.lastIndex: Int get() = size - 1
val ShortArray.lastIndex: Int get() = size - 1
val IntArray.lastIndex: Int get() = size - 1
val LongArray.lastIndex: Int get() = size - 1
val FloatArray.lastIndex: Int get() = size - 1
val DoubleArray.lastIndex: Int get() = size - 1

val <T> Array<T>.indices: IntRange get() = 0 until size
val BooleanArray.indices: IntRange get() = 0 until size
val ByteArray.indices: IntRange get() = 0 until size
val CharArray.indices: IntRange get() = 0 until size
val ShortArray.indices: IntRange get() = 0 until size
val IntArray.indices: IntRange get() = 0 until size
val LongArray.indices: IntRange get() = 0 until size
val FloatArray.indices: IntRange get() = 0 until size
val DoubleArray.indices: IntRange get() = 0 until size

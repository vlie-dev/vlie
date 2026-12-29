//! tests: K08001 unsigned-companion-constants
//! verdict: kotlinc 2.4.20 reject h=49b9eb7b9d1c804f INITIALIZER_TYPE_MISMATCH@17:24 INITIALIZER_TYPE_MISMATCH@18:26
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun accepted(): UInt {
    val uMax: UInt = UInt.MAX_VALUE
    val uMin: UInt = UInt.MIN_VALUE
    val ulMax: ULong = ULong.MAX_VALUE
    val ubMax: UByte = UByte.MAX_VALUE
    val usMax: UShort = UShort.MAX_VALUE
    val empty: IntRange = IntRange.EMPTY
    return if (ulMax > 0uL && ubMax > 0u && usMax > 0u && empty.isEmpty()) uMax else uMin
}

fun rejected() {
    val signedInt: Int = UInt.MAX_VALUE //~ K08001
    val signedLong: Long = ULong.MAX_VALUE //~ K08001
}

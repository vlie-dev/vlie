//! tests: K11003 receiver-spread-of-non-array
//! tests: K11003 spread-boxed-array-for-primitive-vararg
//! tests: K11003 spread-of-non-array
//! tests: K11003 spread-star-array-mismatch
//! verdict: kotlinc 2.4.20 reject h=6e6b9cd2958cb64a ARGUMENT_TYPE_MISMATCH@26:15 ARGUMENT_TYPE_MISMATCH@27:18 ARGUMENT_TYPE_MISMATCH@28:15 ARGUMENT_TYPE_MISMATCH@29:24
//! tests: K11003 spread-star-array-to-any
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun takeAny(vararg xs: Any?) {}
fun takeInts(vararg xs: Int) {}
fun takeStrings(vararg xs: String) {}

class Receiver {
    fun takeInts(vararg xs: Int) {}
}

fun use(
    starArr: Array<*>,
    intArr: IntArray,
    boxedInts: Array<Int>,
    receiver: Receiver,
) {
    takeAny(*starArr)
    takeInts(*intArr)
    takeInts(*boxedInts) //~ K11003 spread-boxed-array-for-primitive-vararg
    takeStrings(*starArr) //~ K11003 spread-star-array-mismatch
    takeInts(*123) //~ K11003 spread-of-non-array
    receiver.takeInts(*123) //~ K11003 receiver-spread-of-non-array
}

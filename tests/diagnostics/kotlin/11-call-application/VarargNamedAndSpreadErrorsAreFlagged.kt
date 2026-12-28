//! verdict: kotlinc 2.4.20 reject h=cbeff0ecadd6f272 NO_VALUE_FOR_PARAMETER@10:5 NAMED_PARAMETER_NOT_FOUND@10:10 ARGUMENT_PASSED_TWICE@11:21 ARGUMENT_PASSED_TWICE@12:10 SPREAD_OF_NULLABLE@13:7 ARGUMENT_TYPE_MISMATCH@13:8 NON_VARARG_SPREAD@14:16 ARGUMENT_TYPE_MISMATCH@14:17 ARGUMENT_TYPE_MISMATCH@15:32 MIXING_NAMED_AND_POSITIONAL_ARGUMENTS@16:25
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun v(vararg xs: Int, tag: String) {}
fun withNonTrailingDefault(a: Int = 0, b: String) {}
fun mixedDefault(a: Int = 0, b: Int, c: Int = 1) {}

fun use(arr: IntArray, nullArr: IntArray?) {
    v(1, nope = "a") //~ K11004 unknown-named-with-vararg
    v(1, tag = "a", tag = "b") //~ K11005 duplicate-named-with-vararg
    v(1, xs = intArrayOf(2), tag = "a") //~ K11005 positional-and-named-vararg
    v(*nullArr, tag = "a") //~ K11009 spread-of-nullable-non-trailing-vararg
    v(1, tag = *arr) //~ K11008 non-vararg-spread-after-vararg
    withNonTrailingDefault(b = 1) //~ K11003 wrong-type-named-after-default
    mixedDefault(b = 1, 2) //~ K11007 positional-after-reordered-named-past-default
}

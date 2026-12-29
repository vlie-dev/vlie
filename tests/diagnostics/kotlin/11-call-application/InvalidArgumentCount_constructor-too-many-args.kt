//! tests: K11002 constructor-too-many-args
//! tests: K11003 constructor-spread-of-non-array
//! tests: K11004 constructor-unknown-named-arg
//! tests: K11005 constructor-duplicate-named-arg
//! tests: K11006 constructor-java-bytecode-named-arg
//! tests: K11008 constructor-non-vararg-spread
//! tests: K11009 constructor-spread-of-nullable
//! verdict: kotlinc 2.4.20 reject h=6cbf847b71c3c2b5 NONE_APPLICABLE@16:13 NO_VALUE_FOR_PARAMETER@16:13 NAMED_ARGUMENTS_NOT_ALLOWED@16:18 NAMED_PARAMETER_NOT_FOUND@16:18 NO_VALUE_FOR_PARAMETER@17:5 NAMED_PARAMETER_NOT_FOUND@17:9 ARGUMENT_PASSED_TWICE@18:16 TOO_MANY_ARGUMENTS@19:15 NON_VARARG_SPREAD@20:9 ARGUMENT_TYPE_MISMATCH@20:10 SPREAD_OF_NULLABLE@21:14 ARGUMENT_TYPE_MISMATCH@21:15 ARGUMENT_TYPE_MISMATCH@22:15
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Box(val a: Int, val b: Int = 1)
class Variadic(vararg val xs: Int)

fun use(arr: IntArray, nullArr: IntArray?) {
    java.io.File(pathname = "x") //~ K11006 constructor-java-bytecode-named-arg
    Box(nope = 1) //~ K11004 constructor-unknown-named-arg
    Box(a = 1, a = 2) //~ K11005 constructor-duplicate-named-arg
    Box(1, 2, 3) //~ K11002 constructor-too-many-args
    Box(*arr) //~ K11008 constructor-non-vararg-spread
    Variadic(*nullArr) //~ K11009 constructor-spread-of-nullable
    Variadic(*123) //~ K11003 constructor-spread-of-non-array
}

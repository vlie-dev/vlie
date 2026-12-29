//! verdict: kotlinc 2.4.20 reject h=8e01fc715fa3cf9d INITIALIZER_TYPE_MISMATCH@15:27 INITIALIZER_TYPE_MISMATCH@17:27
//! at: K46001@12:26
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import java.util.concurrent.ForkJoinPool

fun take(x: Int): String = ""
fun <T> take(x: T): T = x

fun use(): Int {
    val pool = ForkJoinPool(1)
    val submitted: Int = pool.submit<Int> { 1 }.get() //~ K46001
    val generic: Int = take<Int>(1)
    val plain: String = take(1)
    val wrongPool: String = pool.submit<Int> { 1 }.get() //~ K08001
    //~^ K46001
    val wrongTake: String = take<Int>(1) //~ K08001
    return submitted + generic + plain.length
}

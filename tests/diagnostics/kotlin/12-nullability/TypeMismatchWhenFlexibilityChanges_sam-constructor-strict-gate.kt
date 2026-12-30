//! tests: K12001 java-sam-flexibility-strict
//! verdict: kotlinc 2.4.20 reject h=c2ca3be8301f0176 ARGUMENT_TYPE_MISMATCH@23:42 ARGUMENT_TYPE_MISMATCH@24:47
//! tests: K12017 sam-constructor-strict-gate
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: a/Producer.java =====
package a;

public interface Producer<T> {
    T produce();
}

// ===== file: usage.kt =====
import a.Producer
import java.util.concurrent.Callable
import java.util.function.Function
import java.util.function.Supplier

fun maybe(): String? = null

fun samFlexibilityStrict() {
    val s: Supplier<String> = Supplier { maybe() } //~ K12001
    val f: Function<Int, String> = Function { maybe() } //~ K12001
    val ok1 = Producer<String> { maybe() }
    val ok2: Callable<String> = Callable { maybe() }
    println(s.get().length + f.apply(1).length + ok1.produce().length + ok2.call().length)
//                                               ^ K46001
//                                                                      ^ K46001
}

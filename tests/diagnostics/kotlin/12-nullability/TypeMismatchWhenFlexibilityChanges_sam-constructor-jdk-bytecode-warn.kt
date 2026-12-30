//! tests: K12017 sam-constructor-jdk-bytecode-warn
//! tests: K12017 sam-constructor-labeled-return-warn
//! tests: K12017 sam-constructor-nullable-return-warn
//! tests: K12017 sam-constructor-when-return-warn
//! verdict: kotlinc 2.4.21 accept h=2aea23baa69a16c2 TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES@29:42 TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES@30:47 TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES@32:35 TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES@36:9 TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES@60:61
//! language-version: 2.1
//! options: -XXLanguage:-ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces
//! tests: K12017 sam-constructor-near-miss
//! tests: K12017 suppressed-by-kotlinc-name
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

fun samFlexibilityWarn(flag: Boolean) {
    val s: Supplier<String> = Supplier { maybe() } //~ K12017 sam-constructor-jdk-bytecode-warn
    val f: Function<Int, String> = Function { maybe() } //~ K12017 sam-constructor-nullable-return-warn
    val labeled: Supplier<String> = Supplier {
        if (flag) return@Supplier maybe() //~ K12017 sam-constructor-labeled-return-warn
        "ok"
    }
    val branched: Supplier<String> = Supplier {
        when (flag) {
            true -> maybe() //~ K12017 sam-constructor-when-return-warn
            false -> "ok"
        }
    }
    val ok1: Supplier<String?> = Supplier { maybe() }
    val ok2: Supplier<String> = Supplier { "ok" }
    val ok3 = Producer<String> { maybe() }
    val ok4: Callable<String> = Callable { maybe() }
    println(
        s.get().length +
            f.apply(1).length +
            labeled.get().length +
            branched.get().length +
            (ok1.get()?.length ?: 0) +
            ok2.get().length +
            ok3.produce().length + //~ K46001
            ok4.call().length //~ K46001
    )
}

@Suppress("TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES")
fun suppressedSam(): Supplier<String> = Supplier { maybe() }

fun unsuppressedSamSibling(): Supplier<String> = Supplier { maybe() } //~ K12017

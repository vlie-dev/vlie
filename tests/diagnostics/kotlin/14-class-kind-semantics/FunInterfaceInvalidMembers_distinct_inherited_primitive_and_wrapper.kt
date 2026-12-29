//! verdict: kotlinc 2.4.20 reject h=ffa31e950f387cd8 FUN_INTERFACE_WRONG_COUNT_OF_ABSTRACT_MEMBERS@18:1
// ===== file: j/BoxedOp.java =====
package j;

public interface BoxedOp {
    Integer apply(Integer value);
}
// ===== file: k/MixedBox.kt =====
package k

import j.BoxedOp

interface KotlinIntOp {
    fun apply(value: Int): Int
}

// A Java wrapper and a Kotlin primitive have distinct inherited JVM signatures.
fun interface MixedBox : KotlinIntOp, BoxedOp
           // ^^^^^^^^ K14007 distinct-inherited-primitive-and-wrapper

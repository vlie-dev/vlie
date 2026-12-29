//! verdict: kotlinc 2.4.20 reject h=bf8e30793dc19695 UPPER_BOUND_VIOLATED@6:32
//! tests: K09013 nullable-type-argument-to-k-class
//! tests: K09013 binary-kclass
package p

fun f(k: kotlin.reflect.KClass<String?>) {}
                            // ^^^^^^^ K09013

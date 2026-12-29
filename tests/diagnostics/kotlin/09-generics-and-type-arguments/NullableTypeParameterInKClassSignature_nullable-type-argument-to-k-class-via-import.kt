//! verdict: kotlinc 2.4.20 reject h=4878ec3b76466e1f UPPER_BOUND_VIOLATED@5:17
//! tests: K09013 nullable-type-argument-to-k-class-via-import
import kotlin.reflect.KClass

fun f(k: KClass<Int?>) {}
             // ^^^^ K09013

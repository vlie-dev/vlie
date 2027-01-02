//! verdict: kotlinc 2.5.0 reject h=9e13f667ab2d1853 UPPER_BOUND_VIOLATED@5:29 UPPER_BOUND_VIOLATED@7:24
//! tests: K09013 written-forms
import kotlin.reflect.KClass

fun parenthesized(): KClass<(Int?)>? = null
                         // ^^^^^^ K09013
fun function(): KClass<(() -> Unit)?>? = null
                    // ^^^^^^^^^^^^^ K09013

fun allowed(): KClass<() -> Unit>? = null

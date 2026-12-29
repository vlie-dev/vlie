//! verdict: kotlinc 2.4.20 reject h=78a452c8d96890dd UPPER_BOUND_VIOLATED@5:15
//! tests: K09013 nullable-type-argument-to-k-class-on-property
import kotlin.reflect.KClass

val k: KClass<String?>? = null
           // ^^^^^^^ K09013

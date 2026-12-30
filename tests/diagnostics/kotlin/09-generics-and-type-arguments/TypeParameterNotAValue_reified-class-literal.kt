//! tests: K09016 reified-class-literal
//! verdict: kotlinc 2.4.20 reject h=9614f591d5519997 TYPE_PARAMETER_AS_REIFIED@7:26
inline fun <reified T : Any> classOf() = T::class
inline fun <reified T : Any> nameOf(): String? = T::class.simpleName
inline val <reified T : Any> T.type get() = T::class

fun <T : Any> erased() = T::class //~ K09016 erased-type-parameter

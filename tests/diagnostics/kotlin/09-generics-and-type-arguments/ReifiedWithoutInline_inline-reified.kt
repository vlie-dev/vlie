//! verdict: kotlinc 2.5.0 accept h=565791396eaaa38b
//! tests: K09001 inline-reified
//! expect: none
inline fun <reified T> name(): String = T::class.simpleName ?: ""

//! verdict: kotlinc 2.4.20 accept h=565791396eaaa38b
//! tests: K09001 inline-reified
//! expect: none
inline fun <reified T> name(): String = T::class.simpleName ?: ""

//! verdict: kotlinc 2.5.0 reject h=4b3b7a5fc38341cf ARGUMENT_TYPE_MISMATCH@3:23
fun extend(callback: Int.() -> Int): Int = 0
val rejected = extend { value: Int -> value } //~ K11003 lambda-receiver-extra-parameter

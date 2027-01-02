//! tests: K20001 lexical-type-parameter
//! verdict: kotlinc 2.5.0 reject h=adc45ad85a4dfa05 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@6:9
fun outer() {
    fun <Unit> middle() {
        fun inner(): Unit {
        } //~ K20001 lexical-type-parameter
        fun qualified(): kotlin.Unit {}
    }
}

fun outside(): Unit {}

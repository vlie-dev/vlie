//! tests: K10003 generic-function-result-substitution
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=1ecbb3702802efe8
fun <T> deferred(value: T): () -> T = { value }

fun nestedFunctionResult(): String = deferred("value")()

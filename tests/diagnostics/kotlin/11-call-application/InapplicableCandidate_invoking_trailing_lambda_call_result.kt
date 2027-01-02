//! verdict: kotlinc 2.5.0 accept h=8f0981c61a48e38e
//! tests: K11003 invoking-trailing-lambda-call-result
//! expect: none
fun <T> make(block: () -> T): () -> T = block

fun plain(): Int = make { 1 }()
fun generic(): Int = make<Int> { 2 }()

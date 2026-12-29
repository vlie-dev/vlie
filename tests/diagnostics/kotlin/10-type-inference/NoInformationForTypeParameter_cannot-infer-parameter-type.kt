//! verdict: kotlinc 2.4.20 accept h=7a5f5edae6ce1d74
//! tests: K10003 cannot-infer-parameter-type
//! expect: none
fun applyToInt(block: (Int) -> Int): Int = block(1)

fun useCleanLambdas(): Int {
    val explicit: (Int) -> Int = { x: Int -> x }
    return applyToInt { x -> x } + explicit(1)
}

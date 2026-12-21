//! expect: none
fun applyToInt(block: (Int) -> Int): Int = block(1)

fun useCleanLambdas(): Int {
    val explicit: (Int) -> Int = { x: Int -> x }
    return applyToInt { x -> x } + explicit(1)
}

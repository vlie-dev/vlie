//! at: K22003@6:9 K22003@13:9
//! verdict: kotlinc 2.4.20 reject h=e7444dbdb88e90a7 ELSE_MISPLACED_IN_WHEN@6:9 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@9:1 ELSE_MISPLACED_IN_WHEN@13:9
// The arms after an `else` that is not last are not dead code.
fun completes(x: Int): Int {
    when (x) {
        else -> return 1
        1 -> println(x)
    }
} //~ K20001 arm-after-else-completes

fun returns(x: Int): Int {
    when (x) {
        else -> return 1
        1 -> return 2
    }
}

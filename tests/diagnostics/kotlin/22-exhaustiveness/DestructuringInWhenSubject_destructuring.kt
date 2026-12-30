//! verdict: kotlinc 2.5.0 reject h=7927a01d37ade0aa ILLEGAL_DECLARATION_IN_WHEN_SUBJECT@2:39
fun f(p: Pair<Int, Int>): Int = when (val (a, b) = p) {
//                                        ^^^^^^ K22005 destructuring-subject
    else -> 0
}

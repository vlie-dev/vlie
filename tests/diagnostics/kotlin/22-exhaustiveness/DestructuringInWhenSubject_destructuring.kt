fun f(p: Pair<Int, Int>): Int = when (val (a, b) = p) {
//                                        ^^^^^^ K22005 destructuring
    else -> 0
}

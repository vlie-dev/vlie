fun f(x: Int): Int = when (x) {
    else -> 2
//  ^^^^^^^^^ K22003 else-before-entry
    1 -> 1
}

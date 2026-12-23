fun f(x: Int): Int = when (x) {
    else -> 2
//  ^^^^^^^^^ K22003
    1 -> 1
//  ^ K20003
}

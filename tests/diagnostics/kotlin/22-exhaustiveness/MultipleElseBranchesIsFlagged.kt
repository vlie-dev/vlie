fun f(x: Int): Int = when (x) {
    1 -> 1
    else -> 2
//  ^^^^^^^^^ K22003
    else -> 3
//  ^^^^^^^^^ K22002
//          ^ K20003
}

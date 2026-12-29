//! varies: K22003 the entry that follows is another else
fun f(x: Int): Int = when (x) {
    1 -> 1
    else -> 2
//  ^^^^^^^^^ K22003 else-before-entry
    else -> 3
//  ^^^^^^^^^ K22002 second-else
}

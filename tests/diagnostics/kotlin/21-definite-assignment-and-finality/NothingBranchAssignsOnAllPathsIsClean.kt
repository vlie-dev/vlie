//! expect: none
fun assigned(c: Boolean): Int {
    val x: Int
    if (c) x = 1 else error("no value")
    return x
}

//! expect: none
fun f(): Any {
    val a = Int
    val b = String
    val c = Boolean
    return Pair(a, Pair(b, c))
}

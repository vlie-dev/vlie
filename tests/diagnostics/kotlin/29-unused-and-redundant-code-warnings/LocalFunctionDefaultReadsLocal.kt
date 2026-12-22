//! tests: K29001 local-function-default
//! options: -Wextra
//! expect: none
fun localDefault(): Int {
    val base = 3
    fun g(a: Int = base) = a
    return g()
}

fun templateDefault(): String {
    val name = "a"
    fun g(s: String = "$name") = s
    return g()
}

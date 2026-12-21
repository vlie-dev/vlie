//! tests: K29001 local-function-default
//! enable: K29001, K29002, K29003, K29004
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

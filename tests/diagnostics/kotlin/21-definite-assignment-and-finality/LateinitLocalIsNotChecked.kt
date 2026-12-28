//! expect: none
//! tests: K21001 lateinit-local
//! verdict: kotlinc 2.4.20 accept h=97e2b7891cdf8cba
// A read of a `lateinit` local throws when nothing has assigned it, so the
// compiler asks for no assignment before it.
fun direct(flag: Boolean) {
    lateinit var name: String
    if (flag) {
        name = "a"
    } else if (name.isEmpty()) {
        name = "b"
    }
    println(name)
    name = "c"
    println(name)
}

fun assignedByLambda(later: (() -> Unit) -> Unit) = run {
    lateinit var name: String
    later { name = "a" }
    later { name = "b" }
    println(name)
}

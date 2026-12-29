//! tests: K10005 bound-rewritten-from-informed-variable
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=368e135d083b9f62
fun <T, U : T> after(t: T): U = TODO()
fun <T, U : List<T>> afterList(t: T): U = TODO()

fun useIt() {
    val a = after("a")
    val b = afterList("a")
}

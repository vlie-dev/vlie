//! expect: none
fun doSomething() {}

fun f(cond: Boolean) {
    if (cond) doSomething()
}

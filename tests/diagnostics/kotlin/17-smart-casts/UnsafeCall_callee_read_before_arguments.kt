//! tests: K12004 callee-read-before-arguments
// A callee is read before the arguments of its call, so what an argument
// proves about it comes too late.
fun local(g: ((Any) -> Unit)?) {
    g(g!!) //~ K12006
}

fun value(a: Any) {
    a(a as String) //~ K06007
}

fun argumentsKeepTheCast(g: ((Any) -> Unit)?) {
    g!!
    g(g)
}

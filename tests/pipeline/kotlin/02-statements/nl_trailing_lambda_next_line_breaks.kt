fun f() {
    fun g(block: () -> Unit) {}

fun test() {
    g()
    { println("separate block, not trailing lambda") }
}
}

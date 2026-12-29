fun f() {
    val v = fun bar(block: () -> Unit) {}
fun foo() {
    bar<Unit> { }
    bar<Unit> { }.also { }
}
}

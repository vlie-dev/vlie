//! expect: none
fun runNonInline(block: () -> Unit) {
    block()
}

fun f() {
    runNonInline(myLabel@{ return@myLabel })
}

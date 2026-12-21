//! expect: none
fun <T> runIt(block: () -> T): T = block()

fun f() {
    runIt<Unit> {
    }
}

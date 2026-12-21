//! expect: none
inline fun runIt(noinline block: () -> Unit, crossinline after: () -> Unit) {
    block()
    after()
}

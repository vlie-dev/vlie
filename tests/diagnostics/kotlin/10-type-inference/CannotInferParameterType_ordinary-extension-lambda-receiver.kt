//! verdict: kotlinc 2.4.20 accept h=64f46cb9ff8fffe2
//! tests: K10006 ordinary-extension-lambda-receiver
//! expect: none
// Regression / positive case for the lambda-receiver-binding change: an
// ordinary (non-generic, non-builder) extension-function-type lambda
// parameter binds a real, already-concrete receiver type, and a bare call
// inside its body resolves against that receiver's own member set - the
// same mechanism a builder lambda relies on, exercised here without any
// postponed type variable involved at all.
class Box {
    fun set(item: String) {}
}

fun withBox(block: Box.() -> Unit) {
    val b = Box()
    b.block()
}

fun use() {
    withBox {
        set("x")
    }
}

//! expect: none
object Registry {
    operator fun invoke(): Registry = this
}

fun make() {
    val x = Registry()
}

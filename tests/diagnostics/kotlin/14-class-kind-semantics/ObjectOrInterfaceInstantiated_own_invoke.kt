//! expect: none
//! tests: K14035 own-invoke
object Registry {
    operator fun invoke(): Registry = this
}

fun make() {
    val x = Registry()
}

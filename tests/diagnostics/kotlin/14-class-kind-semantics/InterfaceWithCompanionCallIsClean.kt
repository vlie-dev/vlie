//! expect: none
interface Bar {
    companion object {
        operator fun invoke(): Bar = object : Bar {}
    }
}

fun make() {
    val x = Bar()
}

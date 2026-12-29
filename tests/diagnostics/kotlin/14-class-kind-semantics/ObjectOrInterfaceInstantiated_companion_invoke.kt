//! expect: none
//! tests: K14035 companion-invoke
interface Bar {
    companion object {
        operator fun invoke(): Bar = object : Bar {}
    }
}

fun make() {
    val x = Bar()
}

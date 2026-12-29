//! expect: none
//! tests: K16006 provide-delegate
object Provider {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

object Box {
    operator fun provideDelegate(thisRef: Any?, property: Any?): Provider = Provider
}

fun f() {
    val x by Box
}

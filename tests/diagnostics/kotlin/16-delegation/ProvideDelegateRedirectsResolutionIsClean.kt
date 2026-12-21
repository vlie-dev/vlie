//! expect: none
object Provider {
    operator fun getValue(thisRef: Int, property: Int): Int = 1
}

object Box {
    operator fun provideDelegate(thisRef: Int, property: Int): Provider = Provider
}

fun f() {
    val x by Box
}

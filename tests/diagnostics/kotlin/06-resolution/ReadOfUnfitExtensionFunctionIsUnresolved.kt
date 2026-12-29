package r

fun String.shout() {}

fun libraryExtension() {
    val a = map
//          ^^^ K06004
}

fun sameFileExtension() {
    val b = shout
//          ^^^^^ K06004
}

class Other {
    fun wrongReceiver() {
        val c = shout
//              ^^^^^ K06011
    }
}

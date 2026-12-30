//! verdict: kotlinc 2.4.20 reject h=d598cbeb43ed8ff1 UNRESOLVED_REFERENCE@9:13 UNRESOLVED_REFERENCE@14:13 FUNCTION_CALL_EXPECTED@20:17 UNRESOLVED_REFERENCE_WRONG_RECEIVER@20:17
//! tests: K06004 read-of-unfit-extension-function
//! tests: K06011 read-of-unfit-extension-function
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

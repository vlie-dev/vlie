//! tests: K16006 no-get-value
object Broken

fun f() {
    val x by Broken
          // ^^^^^^ K16006
}

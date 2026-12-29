//! tests: K16007 no-get-value
object Broken

class Holder {
    val x by Broken
          // ^^^^^^ K16007
}

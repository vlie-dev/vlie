//! tests: K16006 independent-delegates
//! tests: K16007 independent-delegates
object Broken

class Holder {
    val member by Broken
               // ^^^^^^ K16007
}

fun f() {
    val local by Broken
              // ^^^^^^ K16006
}

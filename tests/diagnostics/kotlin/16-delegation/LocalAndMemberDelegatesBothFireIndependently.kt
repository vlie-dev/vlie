object Broken

class Holder {
    val member by Broken
               // ^^^^^^ K16007
}

fun f() {
    val local by Broken
              // ^^^^^^ K16006
}

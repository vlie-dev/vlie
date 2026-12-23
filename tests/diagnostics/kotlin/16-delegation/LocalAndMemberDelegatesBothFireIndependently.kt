object Broken

class Holder {
    val member by Broken
               // ^^^^^^ K16016
}

fun f() {
    val local by Broken
              // ^^^^^^ K16014
}

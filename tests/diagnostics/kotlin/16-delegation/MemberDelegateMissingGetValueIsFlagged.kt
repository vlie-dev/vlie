object Broken

class Holder {
    val x by Broken
          // ^^^^^^ K16007
}

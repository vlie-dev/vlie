//! tests: K16016 wrong-arity
object Cell {
    operator fun getValue(thisRef: Int): Int = 1 //~ K18002
}

class Holder {
    val x by Cell
          // ^^^^ K16016
}

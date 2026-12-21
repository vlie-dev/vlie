object Cell {
    operator fun getValue(thisRef: Int): Int = 1
}

class Holder {
    val x by Cell
          // ^^^^ K16007
}

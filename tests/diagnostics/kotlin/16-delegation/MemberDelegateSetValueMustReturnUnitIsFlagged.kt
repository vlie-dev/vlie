object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int): Int = value
}

class Holder {
    var x by Cell
          // ^^^^ K16017
}

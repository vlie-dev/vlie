class Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 0
}

@JvmInline
value class Id(val v: Int) {
    val y: Int by Cell()
     // ^ K14037 delegate
}

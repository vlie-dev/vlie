data class Point(val x: Int, val y: Int) {
    fun copy(x: Int, y: Int): Point = this
     // ^^^^ K14021 copy
}

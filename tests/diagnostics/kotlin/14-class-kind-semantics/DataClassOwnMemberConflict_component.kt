data class Point(val x: Int, val y: Int) {
    fun component1(): Int = x
     // ^^^^^^^^^^ K14021 component
}

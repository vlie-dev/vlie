data class D(val x: Int, val y: Int, val z: Int)
fun foo(): Int {
    val (x, y, z) = D(1, 2, 3)
    return y + z
}

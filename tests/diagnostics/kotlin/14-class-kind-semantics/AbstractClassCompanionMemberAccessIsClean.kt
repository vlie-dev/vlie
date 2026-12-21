//! expect: none
fun make() {
    val x = Shape.UNIT
}

abstract class Shape {
    companion object {
        val UNIT = 1
    }
}

//! expect: none
//! tests: K14031 companion-member
fun make() {
    val x = Shape.UNIT
}

abstract class Shape {
    companion object {
        val UNIT = 1
    }
}

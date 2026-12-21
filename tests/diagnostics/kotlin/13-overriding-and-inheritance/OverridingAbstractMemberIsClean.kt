//! expect: none
abstract class Shape {
    abstract fun area(): Int
}

class Square(val side: Int) : Shape() {
    override fun area(): Int = side * side
}

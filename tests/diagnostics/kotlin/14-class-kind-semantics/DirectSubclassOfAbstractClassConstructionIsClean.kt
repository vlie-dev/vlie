//! expect: none
fun make(): Shape {
    return Circle()
}

abstract class Shape

class Circle : Shape()

//! expect: none
fun make(): Shape {
    return Circle()
}

sealed class Shape

class Circle : Shape()

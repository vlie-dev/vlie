//! expect: none
//! tests: K14031 concrete-subclass
fun make(): Shape {
    return Circle()
}

abstract class Shape

class Circle : Shape()

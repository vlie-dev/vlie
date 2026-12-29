//! expect: none
//! tests: K14032 concrete-subclass
fun make(): Shape {
    return Circle()
}

sealed class Shape

class Circle : Shape()

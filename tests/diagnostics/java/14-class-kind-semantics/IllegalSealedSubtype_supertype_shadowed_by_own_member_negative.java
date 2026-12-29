//! tests: J14016 supertype-shadowed-by-own-member
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a3152c61bf2c5e46
// A class's `extends` clause sits outside its body, so its own member types
// aren't in scope there (JLS 6.3, 8.1.4): `Shapes extends Shape` extends the
// top-level `Shape`, not the sealed member class of that name, which only
// its own members extend.
class Shape {}

class Shapes extends Shape {
    sealed class Shape permits Square, Circle {}

    final class Square extends Shape {}

    final class Circle extends Shape {}
}

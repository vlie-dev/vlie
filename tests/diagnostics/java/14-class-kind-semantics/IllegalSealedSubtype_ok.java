//! tests: J14016 listed-subclass
//! tests: J14015 listed-direct-subclass
//! expect: none
//! verdict: javac 27.0.1.1 accept h=39cb3bcac33e15a6
sealed class Shape permits Circle, Square {} final class Circle extends Shape {} non-sealed class Square extends Shape {}

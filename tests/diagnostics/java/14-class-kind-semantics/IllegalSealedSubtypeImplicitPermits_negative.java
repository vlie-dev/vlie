//! tests: J14016 implicit-permits
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b09f58141f0ea2a2
sealed interface Shape {}

final class Circle implements Shape {}

non-sealed class Square implements Shape {}

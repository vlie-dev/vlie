//! expect: none
//! verdict: javac 25.0.5 accept h=262a8dd9c00849c3
sealed class Shape permits Circle {}
final class Circle extends Shape {}

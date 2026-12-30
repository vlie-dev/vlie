//! release: 17
//! tests: J27003 at-release-17
//! expect: none
//! verdict: javac 27.0.1.1 accept h=287eeed2f155bf2e
sealed class Shape permits Circle {}
final class Circle extends Shape {}

//! tests: J01019 type-before-body
//! verdict: javac 27.0.1.1 reject h=88fb138163ce7c3f compiler.err.expected@4:10
class Point {
    Point {}
//       ^ J01019 type-before-body
}

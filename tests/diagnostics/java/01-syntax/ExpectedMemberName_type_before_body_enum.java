//! tests: J01019 type-before-body
//! verdict: javac 25.0.5 reject h=d80374cce6f70295 compiler.err.expected@5:10
enum Color {
    RED;
    Color {}
//       ^ J01019 type-before-body
}

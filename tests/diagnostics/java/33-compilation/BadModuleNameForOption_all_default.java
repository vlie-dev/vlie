//! tests: J33017 add-modules-name-only-the-launcher-knows
//! options: --add-modules ALL-DEFAULT
//! compilation: J33017
//! verdict: javac 27.0.1.1 reject h=4cfa9f67e4efb899 compiler.err.bad.name.for.option@0:0
// The `java` launcher accepts `ALL-DEFAULT`, and javac reads it as a module
// name, which no identifier with a `-` is.
class AllDefault {
}

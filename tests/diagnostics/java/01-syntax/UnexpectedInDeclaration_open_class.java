//! tests: J01027 open-before-class
//! verdict: javac 27.0.1.1 reject h=939e1e67e1336d4c compiler.err.expected.module@3:6
open class Shapes {}
//~^ J01027 open-before-class

//! release: 15
//! tests: J02010 static-class-in-inner-class-below-release-16
//! verdict: javac 25.0.5 reject h=123d4e4c19718485 compiler.err.mod.not.allowed.here@6:16
class Outer {
    class Inner {
        static class Deeper {}
//      ^^^^^^ J02010 static-class-in-inner-class-below-release-16
    }
}

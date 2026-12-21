//! verdict: javac 25.0.5 reject h=23f4fcf4c7b5a2e2 compiler.err.illegal.start.of.expr@2:21
class Foo { int x = << 2; }
                 // ^^ J01029 binary-operator-at-start

//! verdict: javac 25.0.5 reject h=4e8452eeb3550ee7 compiler.err.illegal.start.of.expr@2:21
class Foo { int x = >> 5; }
                 // ^^ J01029 binary-operator-at-start

//! verdict: javac 25.0.5 reject h=a0a98af424155a3f compiler.err.illegal.start.of.expr@2:21
class Foo { int x = && true; }
                 // ^^ J01029 binary-operator-at-start

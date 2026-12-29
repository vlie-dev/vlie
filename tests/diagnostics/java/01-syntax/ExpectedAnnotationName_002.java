//! verdict: javac 27.0.1.1 reject h=693d1764a8f46b9d compiler.err.expected@2:14 compiler.err.illegal.start.of.type@4:1
class Foo { @
         // ^ J01018 at-before-closing-brace
}

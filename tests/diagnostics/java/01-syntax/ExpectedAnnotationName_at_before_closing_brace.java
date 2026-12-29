//! verdict: javac 27.0.1.1 reject h=f0b0d6693394a645 compiler.err.expected@2:14 compiler.err.illegal.start.of.type@4:1
class Foo { @
         // ^ J01018 at-before-closing-brace
}
//~^ J01033

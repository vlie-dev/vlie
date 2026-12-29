//! verdict: javac 27.0.1.1 reject h=174ecf47dede9dcb compiler.err.expected@2:34
class Foo { void bar() { assert @
                             // ^ J01018 at-before-literal
true; } }

//! verdict: javac 27.0.1.1 reject h=fa576ffd904b35bb compiler.err.expected2@2:23
class Foo { void bar() ++ { } }
                    // ^^ J01048 operator-before-body

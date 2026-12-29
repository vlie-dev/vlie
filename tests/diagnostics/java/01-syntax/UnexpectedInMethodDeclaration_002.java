//! verdict: javac 27.0.1.1 reject h=2be237d91df9f9ca compiler.err.expected2@2:23
class Foo { void bar() 123 { } }
                    // ^^^ J01048 number-before-body

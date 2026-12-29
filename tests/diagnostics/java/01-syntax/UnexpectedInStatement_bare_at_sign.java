//! verdict: javac 27.0.1.1 reject h=8faefc27c1b9e6ad compiler.err.expected@2:27
class Foo { void bar() { @ int x = 1; } }
                      // ^ J01028 bare-at-sign

//! verdict: javac 27.0.1.1 reject h=b8c2a5936b6bde9f compiler.err.expected@2:13
class Foo<T, 123> { }
          // ^^^ J01061 number-after-comma

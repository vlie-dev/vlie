//! verdict: javac 27.0.1.1 reject h=af84a0b6a313c086 compiler.err.illegal.start.of.type@2:19
record Foo(int x, 123) { }
               // ^^^ J01037 number-as-component

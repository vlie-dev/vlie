//! verdict: javac 27.0.1.1 reject h=190e4c19adcf3044 compiler.err.illegal.start.of.type@2:21
record Foo(int x) { 123 }
                 // ^^^ J01041 number-in-record-body

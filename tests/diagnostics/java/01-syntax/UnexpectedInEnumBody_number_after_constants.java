//! verdict: javac 27.0.1.1 reject h=b949495c6b8343b6 compiler.err.enum.constant.expected@2:18
enum Foo { A, B, 123 }
              // ^^^ J01038 number-after-constants

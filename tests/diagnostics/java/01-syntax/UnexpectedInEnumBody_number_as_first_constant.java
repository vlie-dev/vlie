//! verdict: javac 27.0.1.1 reject h=347a74fca09abc30 compiler.err.enum.constant.expected@2:12
enum Foo { 123 }
        // ^^^ J01038 number-as-first-constant

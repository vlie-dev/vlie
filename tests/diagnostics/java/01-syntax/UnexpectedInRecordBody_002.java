//! verdict: javac 27.0.1.1 reject h=bbcb3fabffe60ec9 compiler.err.illegal.start.of.type@2:26
record Foo(int x) { @Bar }
                 // ^ J01041 annotation-without-member

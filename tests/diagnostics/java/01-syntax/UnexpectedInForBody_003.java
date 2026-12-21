//! verdict: javac 25.0.5 reject h=448905e173471e30 compiler.err.illegal.start.of.type@2:67
class Foo { void bar() { for (int i = 0; i < 10; i++) @Deprecated } }
                                                   // ^ J01052 annotation-as-body

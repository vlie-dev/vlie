//! verdict: javac 25.0.5 reject h=c4292732a7ab855d compiler.err.illegal.start.of.type@2:80
class Foo { void bar() { for (int i = 0; i < 10; i++) @SuppressWarnings("all") } }
                                                   // ^ J01052 annotation-as-body

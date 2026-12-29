//! verdict: javac 27.0.1.1 reject h=8c25d1a74f6d7ffb compiler.err.illegal.start.of.expr@2:51
class Foo { void bar(int x) { switch (x) { case 1 @Annotate : break; } } }
                                               // ^ J01031 annotation-after-case-value

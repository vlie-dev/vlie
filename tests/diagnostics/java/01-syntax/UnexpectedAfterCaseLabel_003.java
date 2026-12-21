//! verdict: javac 25.0.5 reject h=2931b293939fb41b compiler.err.illegal.start.of.expr@2:51
class Foo { void bar(int x) { switch (x) { case 3 @SuppressWarnings : break; } } }
                                               // ^ J01031 annotation-after-case-value

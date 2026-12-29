//! verdict: javac 27.0.1.1 reject h=9598122b739afb28 compiler.err.illegal.start.of.expr@2:49 compiler.err.illegal.start.of.expr@2:52
class Foo { void bar(int x) { switch (x) { case >> : break; } } }
                                             // ^^ J01031 operator-as-case-value

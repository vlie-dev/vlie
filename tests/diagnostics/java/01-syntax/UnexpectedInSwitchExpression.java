//! verdict: javac 27.0.1.1 reject h=4cf85c65bfafa689 compiler.err.illegal.start.of.expr@2:61
class C { int f(int x) { return switch (x) { default -> @Foo; }; } }
                                                     // ^ J01058 annotation-as-default-rule-body

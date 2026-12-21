//! verdict: javac 25.0.5 reject h=44fde9737025bc03 compiler.err.illegal.start.of.expr@2:65
class C { int f(int x) { return switch (x) { case 2 -> @Override; default -> 0; }; } }
                                                    // ^ J01058 annotation-as-case-rule-body

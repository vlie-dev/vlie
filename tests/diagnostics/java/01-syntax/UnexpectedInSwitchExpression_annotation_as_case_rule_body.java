//! verdict: javac 25.0.5 reject h=8589c991e64ebe8d compiler.err.illegal.start.of.expr@2:58
class C { int f(int x) { return switch (x) { case 1 -> @A; default -> 0; }; } }
                                                    // ^ J01058 annotation-as-case-rule-body

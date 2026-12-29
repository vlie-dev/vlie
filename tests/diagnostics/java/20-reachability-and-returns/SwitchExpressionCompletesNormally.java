//! verdict: javac 27.0.1.1 reject h=b075f8431c785c41 compiler.err.rule.completes.normally@2:85
class T { int f(int y, boolean x) { return switch (y) { case 1 -> { if (x) yield 1; } default -> 0; }; } }
                                                               // ^^^^^^^^^^^^^^^^^^^ J20006 yield-on-some-paths

//! verdict: javac 25.0.5 reject h=f182397586303ddf compiler.err.switch.expression.no.result.expressions@2:38
class T { int g(int y, E e) { return switch (y) { case 1 -> throw e; case 2 -> throw e; default -> throw e; }; } } class E extends RuntimeException {}
                                  // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J20007 every-arm-throws

//! varies: an arm that throws from a block
//! verdict: javac 27.0.1.1 reject h=6d9406cf2afdc240 compiler.err.switch.expression.no.result.expressions@3:42
class T { int h(boolean b, E e) { return switch (b ? 1 : 2) { case 1 -> { throw e; } default -> throw e; }; } } class E extends RuntimeException {}
                                      // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J20007 every-arm-throws

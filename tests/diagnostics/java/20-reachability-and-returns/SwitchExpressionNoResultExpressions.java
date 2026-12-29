//! verdict: javac 27.0.1.1 reject h=cbc73eeec8527c9a compiler.err.switch.expression.no.result.expressions@2:38
class T { int f(int y, E e) { return switch (y) { case 1 -> throw e; default -> throw e; }; } } class E extends RuntimeException {}
                                  // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J20007 every-arm-throws

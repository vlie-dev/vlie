//! verdict: javac 27.0.1.1 reject h=9299350ed6fcf1ea compiler.err.illegal.start.of.expr@3:47 compiler.err.illegal.start.of.expr@4:42 compiler.err.illegal.start.of.expr@5:44 compiler.err.illegal.start.of.expr@6:36 compiler.err.illegal.start.of.expr@7:60
class A {
    void ternary(boolean b) { int x = b ? 1 : ; } //~ J01008 missing-operand
    void primitiveCast() { int x = (int) ; } //~ J01008
    void lambdaBody() { Runnable r = () -> ; } //~ J01008
    void trailingArgument() { m(1, ); } //~ J01008
    void guard(Object o) { switch (o) { case String s when -> {} default -> {} } } //~ J01008
    void m(int a) {}
}

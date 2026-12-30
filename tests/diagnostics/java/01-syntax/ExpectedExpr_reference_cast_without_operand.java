//! verdict: javac 27.0.1.1 reject h=b7721f5884571d68 compiler.err.illegal.start.of.expr@3:46 compiler.err.illegal.start.of.expr@4:52 compiler.err.illegal.start.of.expr@5:62
class A {
    void arrayCast() { Object o = (String[]) ; } //~ J01008 reference-cast-without-operand
    void primitiveArrayCast() { Object o = (int[]) ; } //~ J01008
    void genericCast() { Object o = (java.util.List<String>) ; } //~ J01008
}

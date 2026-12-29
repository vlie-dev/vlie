//! verdict: javac 27.0.1.1 reject h=422bccd644d33d04 compiler.err.illegal.start.of.expr@3:30 compiler.err.illegal.start.of.expr@4:36 compiler.err.illegal.start.of.expr@5:45 compiler.err.illegal.start.of.expr@6:37 compiler.err.illegal.start.of.expr@7:47 compiler.err.illegal.start.of.expr@8:35 compiler.err.illegal.start.of.expr@9:48 compiler.err.illegal.start.of.expr@10:37 compiler.err.illegal.start.of.expr@11:48 compiler.err.illegal.start.of.expr@12:33
class A {
    void ifCondition() { if () { m(); } } //~ J01008 missing-statement-expression
    void whileCondition() { while () { m(); } } //~ J01008
    void doCondition() { do { m(); } while (); } //~ J01008
    void switchSelector() { switch () {} } //~ J01008
    void switchExpression() { int x = switch () { default -> 1; }; } //~ J01008
    void forEach() { for (int x : ) { m(); } } //~ J01008
    void throwValue() throws Throwable { throw ; } //~ J01008
    void assertCondition() { assert ; } //~ J01008
    void assertMessage(boolean b) { assert b : ; } //~ J01008
    void lock() { synchronized () { m(); } } //~ J01008
    void m() {}
}

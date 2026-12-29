//! verdict: javac 25.0.5 reject h=229e0031e1a55fe3 compiler.err.illegal.start.of.expr@3:46 compiler.err.illegal.start.of.expr@3:48 compiler.err.illegal.start.of.expr@5:53 compiler.err.illegal.start.of.expr@6:54 compiler.err.illegal.start.of.expr@7:55 compiler.err.illegal.start.of.expr@8:44 compiler.err.illegal.start.of.expr@9:41 compiler.err.illegal.start.of.expr@10:37 compiler.err.illegal.start.of.expr@11:48 compiler.err.illegal.start.of.expr@12:34
class A {
    void operatorWithoutOperands() { int x = * ; } //~ J01029
    //~^ J01008
    void ternaryTrueBranch(boolean b) { int x = b ? : 2; } //~ J01008
    void caseWithoutValue(int i) { switch (i) { case -> {} default -> {} } } //~ J01008
    void caseAfterComma(int i) { switch (i) { case 1, -> {} default -> {} } } //~ J01008
    void updateAfterComma() { for (;; m(), ) { m(); } } //~ J01008
    void arrayElement() { int[] x = {1, , 2}; } //~ J01008
    void arrayIndex() { int x = m()[]; } //~ J01008
    void constructorArgument() { new Object(1, ); } //~ J01008
    void emptyResources() { try () {} finally {} } //~ J01008
    int[] m() { return null; }
}

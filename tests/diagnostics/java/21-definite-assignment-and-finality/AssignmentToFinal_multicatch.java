//! verdict: javac 27.0.1.1 reject h=aad764789aeba718 compiler.err.multicatch.parameter.may.not.be.assigned@8:13
class T {
    void e1() throws NullPointerException { }
    void m() {
        try {
            e1();
        } catch (final NullPointerException | IllegalArgumentException e) {
            e = new RuntimeException();
//          ^ J21006 multi-catch-parameter-assigned
        }
    }
}

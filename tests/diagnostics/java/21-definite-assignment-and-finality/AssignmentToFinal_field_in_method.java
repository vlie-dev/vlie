//! verdict: javac 27.0.1.1 reject h=715f70690938a699 compiler.err.cant.assign.val.to.var@8:9 compiler.err.cant.assign.val.to.var@12:9 compiler.err.cant.assign.val.to.var@14:13
class T {
    final int i = 0;
    static final int K = 1;
    final int blank;
    T() {
        blank = 1;
        K = 2;
//      ^ J21006 constant-field-assigned-in-constructor
    }
    void m(T other) {
        i = 3;
//      ^ J21006 final-field-assigned-in-method
        this.blank = 4;
//      ^^^^^^^^^^ J21006 final-field-assigned-in-method
    }
}

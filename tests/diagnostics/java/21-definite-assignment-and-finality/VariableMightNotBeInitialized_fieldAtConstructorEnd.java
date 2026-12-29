//! verdict: javac 27.0.1.1 reject h=8d2de731947d1af1 compiler.err.var.might.not.have.been.initialized@7:5
class A {
    final int x;

    A(boolean c) {
        if (c) x = 1;
    }
//  ^ J21001 field-unassigned-at-constructor-end

    A() {
        this(true);
    }

    A(int x) {
        this.x = x;
    }
}

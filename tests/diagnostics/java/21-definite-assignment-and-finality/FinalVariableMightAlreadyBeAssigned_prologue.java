//! verdict: javac 27.0.1.1 reject h=1cf42b5012414b17 compiler.err.var.might.already.be.assigned@7:13 compiler.err.var.might.already.be.assigned@13:13 compiler.err.var.might.already.be.assigned@20:9
class C {
    final int x;

    C(int a) {
        x = a;
        this();
//      ^^^^^^ J21002 field-assigned-in-prologue-before-this-call
    }

    C(boolean b) {
        if (b) this.x = 1;
        this();
//      ^^^^^^ J21002 field-assigned-in-prologue-before-this-call
    }

    C(long l) {
        if (l < 0) throw new IllegalArgumentException();
        this();
        x = 2;
//      ^^^^^ J21002 field-assigned-after-prologue-and-this-call
    }

    C() {
        x = 0;
    }
}

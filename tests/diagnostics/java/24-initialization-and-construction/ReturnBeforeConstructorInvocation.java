//! verdict: javac 27.0.1.1 reject h=23777ea162d8cf9b compiler.err.return.before.superclass.initialized@6:20 compiler.err.cant.ref.before.ctor.called@8:9 compiler.err.cant.ref.before.ctor.called@13:20
class A {
    int x;
    void m() {}
    A(int v) {
        if (v < 0) return;
//                 ^^^^^^^ J24006 return-in-prologue
        m();
//      ^ J24002 instance-method-call-in-prologue
        super();
    }
    A() {
        Object o = this;
//                 ^^^^ J24002 this-in-prologue
        super();
    }
}

//! verdict: javac 27.0.1.1 reject h=80d97fd737fef8ff compiler.err.cant.ref.before.ctor.called@6:17 compiler.err.cant.ref.before.ctor.called@12:17
class B {
    final int x;

    B(int a) {
        int y = x;
//              ^ J24002 blank-final-field-read-in-prologue
        this();
    }

    B(long l) {
        int y = x;
//              ^ J24002 blank-final-field-read-in-prologue
        super();
        x = y;
    }

    B() {
        x = 1;
    }
}

//! tests: J21001 field-assigned-by-this-call-after-prologue
//! expect: none
//! verdict: javac 27.0.1.1 accept h=29adeed8dbf3277f
class D {
    final int x;

    public D(int a) {
        if (a < 0) throw new IllegalArgumentException();
        this();
    }

    public D() {
        x = 1;
    }
}

class S {
    final int x;
    final int y;
    { y = 2; }

    S(int a) {
        int b = a + 1;
        super();
        x = b + y;
    }
}

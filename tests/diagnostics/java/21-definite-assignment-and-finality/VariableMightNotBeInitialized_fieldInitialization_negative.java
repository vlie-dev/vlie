//! tests: J21001 field-initialization-paths
//! expect: none
//! verdict: javac 27.0.1.1 accept h=91b35cec47c8bcba
class B {
    final int y;
    { y = 2; }
    B() { }
}

class P {
    final int x;
    P(int x) { this.x = x; }
    P() { this(0); }
    P(String s) { throw new IllegalStateException(s); }
}

class Q {
    static final int S;
    static { S = 1; }
    final int a;
    final int b = 3;
    Q() { a = b; int read = a; }
}

class R {
    final int r;
    R(boolean c) {
        if (c) { r = 1; return; }
        r = 2;
    }
}

//! tests: J07001 instance-members-from-inner-class
//! tests: J07001 static-member-from-static-nested-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ba1f2f9e2518963d
class Outer {
    int n;
    static int s;
    void m() {}
    class Inner {
        int read() { return n + Outer.this.n; }
        void call() { m(); }
    }
    static class Nested {
        int read() { return s + Outer.s; }
    }
}

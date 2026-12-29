//! tests: J10002 qualified-new-outer-generic-call
//! expect: none
//! verdict: javac 27.0.1.1 accept h=db40bc34ae54c5b0
class QualifiedNewOuter {
    class Inner {
        Inner(int x) {}
    }
    static <T> T lookup(Class<T> cls) { return null; }
    Inner create() {
        return lookup(QualifiedNewOuter.class).new Inner(1);
    }
}

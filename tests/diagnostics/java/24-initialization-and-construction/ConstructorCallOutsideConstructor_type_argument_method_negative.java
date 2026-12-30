//! tests: J24007 method-call-with-type-arguments-through-this-or-super
//! expect: none
//! verdict: javac 27.0.1.1 accept h=69cd05c745dee44a
class Base {
    <T> T pick(T value) { return value; }
}

class A extends Base {
    <T> T id(T value) { return value; }

    A() {
        super();
        this.<String>id("a");
    }

    void m() {
        this.<String>id("b");
        super.<Integer>pick(1);
    }

    static void s(A a) {
        a.<String>id("c");
    }
}

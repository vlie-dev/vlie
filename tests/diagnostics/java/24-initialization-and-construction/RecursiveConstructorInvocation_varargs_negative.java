//! tests: J24004 delegation-without-cycle
//! expect: none
//! varies: the call selects a variable-arity constructor
//! verdict: javac 27.0.1.1 accept h=634ce3d8bbab058a
class A {
    A(String s) {
        this(s, 1);
    }

    A(Object... args) {}
}

class B {
    B(String s) {
        this((Object) s);
    }

    B(Object... args) {}
}

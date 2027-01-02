//! tests: J13023 cross-owner-type-variable-bound
//! verdict: javac 27.0.1.1 reject h=4416d1489d10eae3 compiler.err.name.clash.same.erasure.no.override@8:24
class Base {
    void m(Number n) {}
}

class Sub<A extends Number> extends Base {
    <B extends A> void m(B b) {}
    //~^ J13023 cross-owner-type-variable-bound
}

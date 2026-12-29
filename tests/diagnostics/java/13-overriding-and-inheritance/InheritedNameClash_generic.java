//! verdict: javac 27.0.1.1 reject h=2815d91aae5b9af1 compiler.err.name.clash.same.erasure.no.override@8:14 compiler.err.name.clash.same.erasure.no.override@9:35
class Parent {
    void take(Object x) {}
    <T extends Number> void put(java.util.List<T> x) {}
    <T> void erase(T x) {}
}
class Child extends Parent {
    <S> void take(S x) {} //~ J13023 generic-over-non-generic
    <S extends CharSequence> void put(java.util.List<S> x) {} //~ J13023 unequal-bounds
    void erase(Object x) {}
}

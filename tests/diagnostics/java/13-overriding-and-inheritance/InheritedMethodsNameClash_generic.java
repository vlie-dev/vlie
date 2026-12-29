//! verdict: javac 27.0.1.1 reject h=5b1fbde2007300cf compiler.err.name.clash.same.erasure.no.override.1@5:21
interface Sink<X> { <T> void put(X x, T y); }
class Parent { <U> void put(Object x, U y) {} }
class Child extends Parent implements Sink<Integer> {
    public <V> void put(Integer x, V y) {} //~ J13024 generic-bridge-clash
}

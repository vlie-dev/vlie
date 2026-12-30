//! tests: J09008 member-class-of-generic-interface
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e0183e1625661e8c
// JLS 9.5: a class an interface declares is implicitly static, so naming it
// through the raw interface is well formed.
interface Outer<V> {
    class Inner<T> {}
}

class Uses {
    Outer.Inner<String> inner;
}

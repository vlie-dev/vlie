//! tests: J24008 explicit-type-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c55bf7b4dc0ba018
// An explicit constructor call takes type arguments, with and without a
// qualifier (JLS 8.8.7.1).
class Generic {
    <T> Generic(T t) {}
    Generic() { <String>this("x"); }

    class Inner {
        <T> Inner(T t) {}
    }
    static class Sub extends Generic {
        Sub() { <String>super("x"); }
    }
    static class InnerSub extends Inner {
        InnerSub(Generic g) { g.<String>super("x"); }
    }
}

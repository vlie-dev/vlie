//! tests: J06005 reference-signature-declaring-scope
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5a35938d967e0c56

class Outer<T> {
    static class Part {}
    Part pick(Part part) { return part; }
    class Inner<U> { Inner(T first, U second) {} }
}

interface Maker<A, B, R> { R make(A a, B b); }
interface One<A, R> { R make(A a); }

class Client extends Outer<String> {
    void use() {
        Maker<String, String, Outer<String>.Inner<String>> inner = Inner<String>::new;
        One<Outer.Part, Outer.Part> ref = this::pick;
    }

    static void localScope() {
        class Marker {}
        class Local<U> { Local(Marker marker, U value) {} }
        Maker<Marker, String, Local<String>> local = Local<String>::new;
    }
}

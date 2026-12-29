//! tests: J06005 qualified-super-constructor-call-with-type-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ba9fd052aacba52d
// `outer.<T>super(...)` invokes the superclass constructor with an explicit
// outer instance and type arguments (JLS 8.8.7.1), as `outer.super(...)`
// does without them; neither names a method called `super`.
class Outer<A> {
    class Inner {
        Inner() {}

        <T> Inner(T value) {}
    }
}

class Derived extends Outer.Inner {
    Derived() {
        new Outer<String>().super();
    }

    Derived(int a) {
        new Outer<String>().<String>super();
    }

    Derived(String value) {
        new Outer<String>().<String>super(value);
    }
}

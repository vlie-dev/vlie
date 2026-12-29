//! tests: J09013 constructor-of-parameterized-type
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=999d5d8b7e5ca99f
// A constructor invoked through a parameterized superclass, a diamond, a
// typed creation and `this(...)`, and one whose parameters are their own
// erasure, invoked through a raw type.
class Box<T> {
    Box(Class<T> c) {}

    Box(String s) {}
}

class TypedSub extends Box<String> {
    TypedSub() {
        super(String.class);
    }

    TypedSub(int i) {
        this();
    }
}

@SuppressWarnings("rawtypes")
class RawSub extends Box {
    RawSub() {
        super("plain");
    }
}

@SuppressWarnings("rawtypes")
class Creations {
    void m() {
        Box<String> d = new Box<>(String.class);
        Box<String> t = new Box<String>(String.class);
        Object r = new Box("plain");
    }
}

//! tests: J11002 explicit-type-argument-outside-bound-beside-overload
//! verdict: javac 27.0.1.1 reject h=e3a4b2fd2801df8c compiler.err.cant.apply.symbols(-,kindname.method)@22:13 compiler.err.cant.apply.symbols(-,kindname.method)@24:13
// javac checks a generic method's explicit type arguments against its
// bounds before its arguments (JLS 15.12.2.1), so `<X extends Number>
// store(X)` stays a candidate, inapplicable by its bound, beside the
// `store(Integer)` the argument doesn't fit, and beside a two-argument
// overload the bound rules out before its arity.
class Store {
    <X extends Number> void store(X value) {
    }

    void store(Integer value) {
    }

    <X extends Number> void put(X value) {
    }

    <X extends Number> void put(X value, int slot) {
    }

    void use() {
        this.<String>store("x");
//~^ J11002 explicit-type-argument-outside-bound-beside-overload
        this.<String>put("x");
//~^ J11002 explicit-type-argument-outside-bound-beside-overload
    }
}

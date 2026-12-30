//! verdict: javac 27.0.1.1 reject h=ff35646fbd2179ee compiler.err.cant.apply.symbols(-,kindname.method)@12:13
// Two type arguments for `<T> void m(T t)`, beside a `m(int)` whose
// parameter the argument doesn't fit: both candidates are inapplicable, one
// by its type-argument count and one by its argument, so javac reports
// `cant.apply.symbols` and not the count alone.
class Counts {
    <T> void m(T t) {}

    void m(int i) {}

    void f() {
        this.<String, Integer>m("x");
        //~^ J11002 wrong-type-argument-count-beside-a-rejecting-overload
    }
}

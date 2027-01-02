//! release: 21
//! tests: J27013 void-type-pattern
//! verdict: javac 27.0.1.1 reject h=55751936d74910c8 compiler.err.void.not.allowed.here@6:29
class VoidTypePattern {
    boolean f(Object o) {
        return o instanceof void v;
//~^ J01072 void-type-pattern
    }
}

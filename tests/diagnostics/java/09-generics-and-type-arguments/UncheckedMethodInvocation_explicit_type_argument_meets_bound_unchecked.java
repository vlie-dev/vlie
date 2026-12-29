//! tests: J09017 explicit-type-argument-meets-bound-unchecked
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=a46f45557620c812 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@19:48
interface Op<T> {
    <C extends Op<T>> C setKind(int kind);
}

@SuppressWarnings("rawtypes")
class Builder {
    <T> Op<T> create() {
        return null;
    }

    void enter(Object o) {}

    // Condition: the raw `Op` written as `C`'s type argument meets `C
    // extends Op<T>` only unchecked (spoon's `JDTTreeBuilder`).
    void raw() {
        enter(this.<String>create().<Op>setKind(1));
        //~^ J09017 explicit-type-argument-meets-bound-unchecked
    }

    // Near miss: a type argument within its bound as declared.
    void typed() {
        enter(this.<String>create().<Op<String>>setKind(1));
    }
}

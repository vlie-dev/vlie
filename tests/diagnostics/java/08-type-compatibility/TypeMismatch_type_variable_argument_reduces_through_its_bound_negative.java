//! tests: J08001 type-variable-argument-reduces-through-its-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1dc1062ba7ea546c
// A type variable passed for a parameter whose declared bound names other
// variables reduces through its own bound with that bound's arguments, so
// `run(transfer)` for a `T extends Transfer<A, S>` gives `V` the caller's
// `A`, with no target as well as with one (JLS 18.2.3, REQ-5806).
// error-prone's `DataFlow.expressionDataflow` is the shape.
class Flow {
    interface Value<V extends Value<V>> {}

    interface Store<S extends Store<S>> {}

    interface Transfer<V extends Value<V>, S extends Store<S>> {}

    interface Result<V extends Value<V>, S extends Store<S>, T extends Transfer<V, S>> {
        V getValue();
    }

    interface Plain<V> {}

    static <V extends Value<V>, S extends Store<S>, T extends Transfer<V, S>> Result<V, S, T> run(
            T transfer) {
        return null;
    }

    static <V, T extends Plain<V>> V first(T t) {
        return null;
    }

    static <A extends Value<A>, S extends Store<S>, T extends Transfer<A, S>> A expression(
            T transfer) {
        return run(transfer).getValue();
    }

    static <A, T extends Plain<A>> A standalone(T t) {
        var a = first(t);
        return a;
    }
}

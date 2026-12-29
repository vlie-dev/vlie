//! tests: J08028 declared-type-within-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8f722bb0d8e0123d
class Targets {
    interface Sink<X extends Number> {
        void take(X x);
    }

    Sink<?> sink = (Integer i) -> { };
    Sink<? extends Number> bounded = (Long l) -> { };
}

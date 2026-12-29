//! tests: J10002 lambda-without-result-fits-any-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cd37a978dfdc3ff8
// A block lambda with no result expression that can't complete normally is
// both void- and value-compatible, so it fits any function type's result and
// infers nothing from it, for a primitive and a reference result, an
// explicitly or implicitly typed parameter, and a bounded or unbounded
// variable (JLS 15.27.2, 18.2.1). The last call returns on one path, so its
// `true` bounds the result as usual.
class LambdaWithoutResultFitsAnyResult {
    interface El {}

    interface Ty<T> extends El {}

    interface Filter<T extends El> {
        boolean matches(T element);
    }

    interface Pred<T> {
        boolean test(T value);
    }

    interface Fn<T> {
        Object apply(T value);
    }

    static <R extends El> void select(Filter<R> filter) {}

    static <R> void pick(Pred<R> predicate) {}

    static <R> void pickReference(Fn<R> function) {}

    void parameterized() {
        select((Ty<String> element) -> {
            throw new ClassCastException();
        });
    }

    void implicit() {
        select(element -> {
            throw new ClassCastException();
        });
    }

    void unbounded() {
        pick((String s) -> {
            throw new ClassCastException();
        });
    }

    void referenceResult() {
        pickReference((String s) -> {
            throw new ClassCastException();
        });
    }

    void returnsOnOnePath() {
        pick((String s) -> {
            if (s.isEmpty()) {
                throw new ClassCastException();
            }
            return true;
        });
    }
}

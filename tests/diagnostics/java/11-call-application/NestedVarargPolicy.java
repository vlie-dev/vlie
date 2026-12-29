//! from: failsafe/DelayableRetryPolicyTest.java
//! tests: J11002 throwing-switch-lambda
//! expect: none
//! verdict: javac 27.0.1.1 accept h=16616005d66bf3cd
import java.util.List;

class NestedVarargPolicy {
    interface Rule<T> {}
    interface First<T> extends Rule<T> {}
    interface Second<T> extends Rule<T> {}
    static <T> First<T> first(T value) { return null; }
    interface Runner<T> {
        <U extends T> U get(java.util.function.Supplier<U> action);
        <U extends T> U get(java.util.function.Function<T, U> action);
    }
    @SafeVarargs
    static <T, P extends Rule<T>> Runner<T> apply(P head, P... rest) { return null; }
    static <T> Runner<T> apply(List<? extends Rule<T>> rules) { return null; }

    int run(Second<Integer> rule) {
        return apply(first(1), rule).get(() -> {
            switch (rule.hashCode()) {
                case 0: throw new IllegalArgumentException();
                default: throw new IllegalStateException();
            }
        });
    }
}

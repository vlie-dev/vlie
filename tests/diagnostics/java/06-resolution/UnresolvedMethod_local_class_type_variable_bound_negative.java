//! tests: J06005 local-class-type-variable-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=074178d9ce9e7384
// A local class's type variable has the members of its declared bounds
// (JLS 4.4, 4.9), an intersection's parts and a bound naming the enclosing
// class's type variable included (error-prone's `ComparisonOutOfRange`
// declares `class MatchAttempt<N extends Number & Comparable<? super N>>`
// inside a lambda).
import java.util.Map;
import java.util.function.Function;

class LocalBounds<E extends CharSequence> {
    void m(Number value, Map<String, Integer> bounds, E text) {
        bounds.forEach((name, range) -> {
            class Attempt<N extends Number & Comparable<? super N>> {
                final N constant;
                final N min;

                Attempt(Function<Number, N> promote) {
                    this.constant = promote.apply(value);
                    this.min = promote.apply(range);
                }

                boolean below() {
                    return constant.compareTo(min) < 0 && constant.byteValue() > 0;
                }
            }
            Attempt<?> attempt = new Attempt<>(Number::longValue);
            attempt.below();
        });
        class Holder<T extends E> {
            T held;

            int length() {
                return held.length();
            }
        }
    }
}

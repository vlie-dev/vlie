//! tests: J08009 nested-call-callback-waits-for-the-outer-candidate
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2b9778f5eb59669c
// `comparingInt(i -> i)` is a generic call holding an implicitly typed lambda,
// passed to an overloaded method. Its `T` is inferred with each candidate's
// parameter, `Comparator<? super Character>`, so the lambda's parameter is a
// `Character` that unboxes to `int`; it is never typed against `Object` first
// (vavr's `CharSeqTest`, guava's flooding tests).
import java.util.Comparator;
import java.util.Optional;
import java.util.function.Function;

class NestedCallCallbackWaitsForOuterCandidate {
    static class Seq<T> {
        Optional<T> one(Comparator<? super T> comparator) {
            return Optional.empty();
        }

        Optional<T> two(Comparator<? super T> comparator) {
            return Optional.empty();
        }

        <U extends Comparable<? super U>> Optional<T> two(Function<? super T, ? extends U> key) {
            return Optional.empty();
        }

        Optional<T> three(Comparator<? super T> comparator) {
            return Optional.empty();
        }

        Optional<T> three(Runnable action) {
            return Optional.empty();
        }
    }

    void use(Seq<Character> seq) {
        seq.one(Comparator.comparingInt(i -> i));
        seq.two(Comparator.comparingInt(i -> i));
        seq.three(Comparator.comparingInt(i -> i));
        Optional<Character> max = seq.two(Comparator.comparingInt(i -> i));
    }
}

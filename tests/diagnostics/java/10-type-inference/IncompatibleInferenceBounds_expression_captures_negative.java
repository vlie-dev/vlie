//! tests: J10002 expression-captures
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=cd0c9a68053a8069
// Values typed by captures meet each other and their bounds as javac's do:
// a lambda typed against `? super CAP` lies above the receiver's capture, a
// capture's fields are its upper bound's, a cast between a capture and the
// type variable bounding it is checked, a conditional of a capture's stream
// and a plain one streams the capture's bound, and a generic call's
// arguments carry captures into inference.
import java.util.Collection;
import java.util.List;
import java.util.function.BiFunction;
import java.util.function.Function;

class ExpressionCaptures<T> {
    interface Either<L, R> {
        <U> Either<U, R> mapLeft(Function<? super L, ? extends U> f);
    }

    static class Tree<T extends Tree<?>> {
        List<T> children;
    }

    interface Traversable<T> {
        Steps<T> iterator();
    }

    interface Steps<T> extends Traversable<T> {
        <U> Steps<U> scanLeft(U zero, BiFunction<? super U, ? super T, ? extends U> op);
    }

    Iterable<? extends T> iterable;

    <L> Either<L, T> mapLeft(Either<?, T> either, L left) {
        Either<L, T> cast = ((Either<?, T>) either).mapLeft(ignored -> left);
        return either.mapLeft(ignored -> left);
    }

    int size(Tree<?> tree) {
        return tree.children.get(0).children.size();
    }

    Object[] toArray() {
        return ((Collection<? extends T>) iterable).toArray();
    }

    static boolean check(Number n) {
        return true;
    }

    boolean conditional(boolean c, List<? extends Number> list, Number n) {
        return (c ? list.stream() : java.util.stream.Stream.of(n)).anyMatch(x -> check(x));
    }

    <T1> T1 first(List<? extends T1> list) {
        return (T1) list.get(0);
    }

    static <T> Steps<T> reverse(Traversable<T> source) {
        return null;
    }

    static <T, U, R extends Traversable<U>> R scanLeft(Traversable<? extends T> source, U zero,
            BiFunction<? super U, ? super T, ? extends U> operation, Function<Steps<U>, R> finisher) {
        return finisher.apply(source.iterator().scanLeft(zero, operation));
    }

    static <T, U, R extends Traversable<U>> R scanRight(Traversable<? extends T> source, U zero,
            BiFunction<? super T, ? super U, ? extends U> operation, Function<Steps<U>, R> finisher) {
        final Steps<? extends T> reversed = reverse(source);
        return scanLeft(reversed, zero, (u, t) -> operation.apply(t, u), us -> finisher.apply(reverse(us)));
    }
}

//! tests: J08001 reference-search-reads-a-type-variable-input
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d7e78a33e8d35a5d
// `Objects::equals` is inexact, because `Objects` also has the `equals(Object)`
// it inherits. Waiting in `fn2`, it is searched once `fn2`'s inputs resolve
// to the `fmap` receiver's element type. The second, unbound search runs
// only when that type is a subtype of the qualifier's class (JLS 15.13.1),
// and a type variable or a capture is one only through its bounds
// (JLS 4.10.2). So the reference finds the static `equals(Object, Object)`
// alone, and `C`, `fmap`'s and `zip`'s `B` are `Boolean`, a capture whose
// upper bound is the intersection `Number & Comparable<CAP>` included. For
// `Box::same`, whose static method takes no `T`, a `T extends Box` and a
// capture of `? extends Box` reach `Box` through their bounds, so the second
// search finds the instance `same(Object)`.
import java.util.Objects;

interface Fn1<A, B> {
    B apply(A a);
}

interface Fn2<A, B, C> extends Fn1<A, Fn1<B, C>> {
    C apply(A a, B b);

    @Override
    default Fn1<B, C> apply(A a) {
        return b -> apply(a, b);
    }

    static <A, B, C> Fn2<A, B, C> fn2(Fn2<A, B, C> fn2) {
        return fn2;
    }
}

interface Applicative<A, App extends Applicative<?, App>> {
}

abstract class Maybe<A> implements Applicative<A, Maybe<?>> {
    abstract A orElse(A other);

    abstract <B> Maybe<B> fmap(Fn1<? super A, ? extends B> fn);

    abstract <B> Maybe<B> zip(Applicative<Fn1<? super A, ? extends B>, Maybe<?>> appFn);
}

class Box {
    static String same(String first, Object second) {
        return first;
    }

    boolean same(Object other) {
        return other == this;
    }
}

abstract class Ranked<R extends Number & Comparable<R>> {
    abstract Maybe<R> value();
}

class Result<S> {
    Maybe<S> maybe;

    boolean sameAs(Object other) {
        return maybe.zip(((Result<?>) other).maybe.fmap(Fn2.fn2(Objects::equals))).orElse(true);
    }

    boolean sameIn(Maybe<S> left, Maybe<S> right) {
        return left.zip(right.fmap(Fn2.fn2(Objects::equals))).orElse(true);
    }

    <T extends CharSequence> boolean bounded(Maybe<T> left, Maybe<T> right) {
        return left.zip(right.fmap(Fn2.fn2(Objects::equals))).orElse(true);
    }

    <T extends Number & Comparable<T>> boolean intersection(Maybe<T> left, Maybe<T> right) {
        return left.zip(right.fmap(Fn2.fn2(Objects::equals))).orElse(true);
    }

    Maybe<Fn1<Object, Boolean>> standalone(Maybe<S> right) {
        Maybe<Fn1<Object, Boolean>> curried = right.fmap(Fn2.fn2(Objects::equals));
        return curried;
    }

    <T extends Box> boolean throughBound(Maybe<T> left, Maybe<T> right) {
        return left.zip(right.fmap(Fn2.fn2(Box::same))).orElse(true);
    }

    boolean intersectionCapture(Maybe<Integer> left, Ranked<?> ranked) {
        return left.zip(ranked.value().fmap(Fn2.fn2(Objects::equals))).orElse(true);
    }

    boolean extendsBox(Maybe<? extends Box> left, Maybe<? extends Box> right) {
        return left.zip(right.fmap(Fn2.fn2(Box::same))).orElse(true);
    }
}

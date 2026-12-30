//! from: functionaljava/fj/control/parallel/ParModule.java
//! tests: J11006 recursive-iterable-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=751e6255ca62e091
import java.util.function.Function;

abstract class RecursiveIterableOverload {
    interface Cursor<T> extends Iterable<Cursor<T>> {
        Cursor<Cursor<T>> positions();
    }
    abstract <A, B> Iterable<B> map(Iterable<A> input, Function<A, B> fn);
    abstract <A, B> Cursor<B> map(Cursor<A> input, Function<A, B> fn);

    <X, Y> Cursor<Y> run(Cursor<X> input, Function<Cursor<X>, Y> fn) {
        return map(input.positions(), fn);
    }
}

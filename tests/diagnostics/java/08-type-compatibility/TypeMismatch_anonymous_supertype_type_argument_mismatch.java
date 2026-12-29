//! verdict: javac 27.0.1.1 reject h=0e8c9957b7384909 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:31 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@24:32
abstract class Iter<T> {
    abstract T next();

    protected final T end() {
        return null;
    }
}

abstract class Holder<N> {
    Iter<N> wrong() {
        return new Iter<N>() {
            N next() {
                String s = end();
                        // ^^^^^ J08001 anonymous-supertype-type-argument-mismatch
                return null;
            }
        };
    }

    static <I> Iter<I> generic() {
        return new Iter<I>() {
            I next() {
                Integer x = end();
                         // ^^^^^ J08001 anonymous-supertype-type-argument-mismatch
                return null;
            }
        };
    }
}

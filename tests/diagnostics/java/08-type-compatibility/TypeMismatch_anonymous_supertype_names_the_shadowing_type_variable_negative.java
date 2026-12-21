//! tests: J08001 anonymous-supertype-names-the-shadowing-type-variable
//! expect: none
//! verdict: javac 25.0.5 accept h=b5f2d0cf2b3ad950
abstract class Iter<T> {
    abstract T next();

    protected final T end() {
        return null;
    }
}

abstract class Traverser<N> {
    private abstract static class Traversal<N> {
        Iter<N> topDown() {
            return new Iter<N>() {
                N next() {
                    return end();
                }
            };
        }
    }

    Iter<N> plain() {
        return new Iter<N>() {
            N next() {
                return end();
            }
        };
    }

    static <I> Iter<I> generic() {
        return new Iter<I>() {
            I next() {
                return end();
            }
        };
    }
}

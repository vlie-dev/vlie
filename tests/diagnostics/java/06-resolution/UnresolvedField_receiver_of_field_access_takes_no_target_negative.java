//! tests: J06006 receiver-takes-no-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3097375e016f7f6a
import java.util.function.BiFunction;

class Euler {
    static final class Pair<T1, T2> {
        final T1 _1;
        final T2 _2;

        Pair(T1 a, T2 b) {
            _1 = a;
            _2 = b;
        }

        <U> U apply(BiFunction<? super T1, ? super T2, ? extends U> f) {
            return f.apply(_1, _2);
        }

        T1 first() {
            return _1;
        }

        static <A, B> Pair<A, B> of(A a, B b) {
            return new Pair<>(a, b);
        }
    }

    static Pair<Integer, Integer> simplify(int n, int d) {
        return Pair.of(n, d);
    }

    static Pair<Integer, Integer> boxed(Integer n, Integer d) {
        return Pair.of(n, d);
    }

    int fields(Pair<Integer, Integer> p) {
        int a = p.apply(Euler::simplify)._2;
        int b = p.apply(Euler::boxed)._2;
        int c = Pair.of(1, 1).apply(Euler::simplify)._2;
        int d = p.apply((n, m) -> Pair.of(n, m))._2;
        return a + b + c + d;
    }

    int calls(Pair<Integer, Integer> p) {
        return p.apply(Euler::simplify).first();
    }

    int returned(Pair<Integer, Integer> p) {
        return p.apply(Euler::simplify)._1;
    }
}

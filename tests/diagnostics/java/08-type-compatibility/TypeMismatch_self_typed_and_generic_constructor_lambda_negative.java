//! expect: none
//! tests: J08001 lambda-argument-of-overloaded-call-types
//! verdict: javac 27.0.1.1 accept h=350d6b38a27a0ebc
// Near miss: self-typed calls (`new Box<T>(...)`, `this(...)`, `super(...)`,
// `other.accept(...)`), non-diamond generic constructors (standalone, nested
// in argument position, and via `this(...)`), and diamonds with generic
// constructors attribute their lambda parameters cleanly (JLS 15.9.3,
// 15.12.2.6, 18.5.2.2).
import java.util.function.BiConsumer;
import java.util.function.Consumer;

class SelfTypedAndGenericCtorLambdaOk {
    static class Box<T extends CharSequence> {
        Box(Consumer<T> c) {}

        Box(int unused) {
            this(x -> {
                int n = x.length();
                CharSequence cs = x;
            });
        }

        void takeT(T val) {}

        void accept(Consumer<T> c) {}

        void test(Box<T> other) {
            Box<T> b = new Box<T>(x -> {
                int n = x.length();
                takeT(x);
            });
            other.accept(x -> {
                int n = x.length();
                takeT(x);
            });
        }
    }

    static class Sub<T extends CharSequence> extends Box<T> {
        Sub() {
            super(x -> {
                int n = x.length();
                CharSequence cs = x;
            });
        }
    }

    static class Gen {
        <U> Gen(U val, Consumer<U> c) {}

        Gen() {
            this("hi", s -> {
                int n = s.length();
            });
        }
    }

    static class Pair<T> {
        <U> Pair(T t, U u, BiConsumer<T, U> c) {}

        T first() {
            return null;
        }
    }

    static void takeGen(Gen g) {}

    void testGenericCtors() {
        Gen g = new Gen("hi", s -> {
            int n = s.length();
        });
        takeGen(new Gen("hi", s -> {
            int n = s.length();
        }));
        Pair<String> p = new Pair<>("hi", 42, (s, n) -> {
            int k = s.length() + n.intValue();
        });
        int len = p.first().length();
    }
}

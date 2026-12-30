//! tests: J08001 lambda-argument-of-overloaded-call
//! verdict: javac 27.0.1.1 reject h=1108e77fe40e996f compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@26:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@30:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@39:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@50:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@64:23 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@68:23 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@72:23 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@76:26
// Self-typed calls (`new Box<T>(...)`, `this(...)`, `super(...)`,
// `other.accept(...)`), non-diamond generic constructors, and diamonds with
// generic constructors must attribute their lambda parameters to the real
// substituted/inferred types (not `Error`), so incompatible uses inside the
// lambda body fire J08001 (JLS 15.9.3, 15.12.2.6, 18.5.2.2).
import java.util.function.BiConsumer;
import java.util.function.Consumer;

class SelfTypedAndGenericCtorLambdaErrors {
    static class Box<T extends CharSequence> {
        Box(Consumer<T> c) {}

        Box(int unused) {
            this(x -> {
                int bad = x;
//                        ^ J08001 lambda-argument-of-overloaded-call
            });
        }

        void accept(Consumer<T> c) {}

        void test(Box<T> other) {
            Box<T> b = new Box<T>(x -> {
                int bad = x;
//                        ^ J08001 lambda-argument-of-overloaded-call
            });
            other.accept(x -> {
                int bad = x;
//                        ^ J08001 lambda-argument-of-overloaded-call
            });
        }
    }

    static class Sub<T extends CharSequence> extends Box<T> {
        Sub() {
            super(x -> {
                int bad = x;
//                        ^ J08001 lambda-argument-of-overloaded-call
            });
        }
    }

    static class Gen {
        <U> Gen(U val, Consumer<U> c) {}

        Gen() {
            this("hi", s -> {
                int bad = s;
//                        ^ J08001 lambda-argument-of-overloaded-call
            });
        }
    }

    static class Pair<T> {
        <U> Pair(T t, U u, BiConsumer<T, U> c) {}
    }

    static void takeGen(Gen g) {}

    void testGenericCtors() {
        Gen g = new Gen("hi", s -> {
            int bad = s;
//                    ^ J08001 lambda-argument-of-overloaded-call
        });
        takeGen(new Gen("hi", s -> {
            int bad = s;
//                    ^ J08001 lambda-argument-of-overloaded-call
        }));
        Pair<String> p1 = new Pair<>("hi", 42, (s, n) -> {
            int bad = s;
//                    ^ J08001 lambda-argument-of-overloaded-call
        });
        Pair<String> p2 = new Pair<>("hi", 42, (s, n) -> {
            String bad = n;
//                       ^ J08001 lambda-argument-of-overloaded-call
        });
    }
}

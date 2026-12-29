//! expect: none
//! tests: J11006 inexact-method-reference-compared-by-subtyping
//! verdict: javac 27.0.1.1 accept h=c10fe797496b6b03
// Exact constructor references (`Foo::new`, implicit default `Def::new`,
// parameterized `Box<String>::new`) and array constructor references
// (`String[]::new`, `int[][]::new`) are exact per JLS 15.13.1, so they are
// pertinent to applicability (JLS 15.12.2.2) and disambiguate overloads
// against void functional interfaces (JLS 15.12.2.5) and infer type
// arguments during applicability (JLS 18.2.1).
import java.util.function.IntConsumer;
import java.util.function.IntFunction;
import java.util.function.Supplier;

class ExactConstructorRefs {
    static class Foo {
        Foo() {}

        void poke() {}
    }

    static class Def {
        void poke() {}
    }

    static class Box<E> {
        E get() {
            return null;
        }
    }

    static int m(Runnable r) {
        return 0;
    }

    static String m(Supplier<Foo> s) {
        return "";
    }

    static int d(Runnable r) {
        return 0;
    }

    static String d(Supplier<Def> s) {
        return "";
    }

    static int b(Runnable r) {
        return 0;
    }

    static String b(Supplier<Box<String>> s) {
        return "";
    }

    static int a(IntConsumer c) {
        return 0;
    }

    static String a(IntFunction<String[]> f) {
        return "";
    }

    static <T> T pick(Supplier<T> s) {
        return s.get();
    }

    static <T> T build(IntFunction<T> f) {
        return f.apply(1);
    }

    void use() {
        String s1 = m(Foo::new);
        String s2 = d(Def::new);
        String s3 = b(Box<String>::new);
        String s4 = a(String[]::new);

        pick(Foo::new).poke();
        pick(Def::new).poke();
        int len1 = pick(Box<String>::new).get().length();
        int len2 = build(String[]::new).length;
        int len3 = build(int[][]::new).length;
    }
}

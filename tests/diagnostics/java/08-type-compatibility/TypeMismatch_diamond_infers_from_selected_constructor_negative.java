//! tests: J08001 diamond-infers-from-selected-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=774c7625603e8b59
import java.util.concurrent.CountDownLatch;

class Var {
    static class TestObservable<T> {
        @SafeVarargs
        TestObservable(T... values) {}

        @SafeVarargs
        TestObservable(CountDownLatch once, CountDownLatch ok, T... values) {}

        TestObservable(T seed, int size) {}
    }

    void f(CountDownLatch a, CountDownLatch b, String o, String e) {
        TestObservable<String> latched = new TestObservable<>(a, b, o, e);
        TestObservable<String> seeded = new TestObservable<>("hello", Integer.MAX_VALUE);
        TestObservable<String> nullLatch = new TestObservable<>(null, b, "one", "two");
        TestObservable<String> plain = new TestObservable<>("one", "two", "three");
    }
}

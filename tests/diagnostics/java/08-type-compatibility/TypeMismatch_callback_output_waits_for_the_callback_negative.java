//! tests: J08001 callback-output-waits-for-the-callback
//! expect: none
//! verdict: javac 27.0.1.1 accept h=552803eca8d16235
import java.util.concurrent.Callable;
import java.util.concurrent.atomic.AtomicReference;

interface Matcher<T> {}

interface Context {
    void complete();
}

class Probe {
    static <T> T until(Callable<T> condition, Matcher<? super T> matcher) {
        return null;
    }

    static Matcher<Object> nullValue() {
        return null;
    }

    static <T> Matcher<T> not(Matcher<T> matcher) {
        return null;
    }

    void await(AtomicReference<Context> ref) {
        Context context = until(ref::get, nullValue());
        until(ref::get, not(nullValue())).complete();
    }
}

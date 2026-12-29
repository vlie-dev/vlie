//! tests: J08009 results-widen-a-plain-argument-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=99fa55321af49634
import java.util.List;
import java.util.concurrent.Callable;

interface Matcher<T> {}

class Probe {
    static <T> T until(Callable<T> condition, Matcher<? super T> matcher) {
        return null;
    }

    static <T> Matcher<T> is(T value) {
        return null;
    }

    static <T> T pick(Callable<T> first, T other) {
        return null;
    }

    void await(List<String> names) {
        until(() -> {
            if (names.isEmpty())
                return false;
            String name = names.get(0);
            if (name.isEmpty())
                return name;
            return null;
        }, is("/bar"));
        Object picked = pick(() -> {
            if (names.isEmpty())
                return false;
            return "x";
        }, "y");
    }
}

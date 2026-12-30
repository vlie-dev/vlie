//! tests: J10002 nested-call-under-super-wildcard
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0627a99812e93102
// A generic call whose result meets `? super T` deeper than its own type
// argument, hamcrest's `assertThat(items, containsInAnyOrder(a))`, joins the
// enclosing inference: `T <: Iterable<? extends U>` with `T :> List<Item>`
// gives `U` the lower bound `Item` beside `Free`, so `U` is `Item`.
import java.util.Collection;
import java.util.List;

class NestedMatchers {
    interface Matcher<T> {}

    static <T> void assertThat(T actual, Matcher<? super T> matcher) {}

    static <T> void assertThat(String reason, T actual, Matcher<? super T> matcher) {}

    @SafeVarargs
    static <T> Matcher<Iterable<? extends T>> containsInAnyOrder(T... items) {
        return null;
    }

    static <T> Matcher<Iterable<? extends T>> one(T item) {
        return null;
    }

    interface Item {}

    static class Free implements Item {}

    List<Item> view() {
        return null;
    }

    void run(Free a, Free b, List<Item> items, Collection<Item> all, List<String> strings) {
        assertThat(items, one(a));
        assertThat(all, containsInAnyOrder(a, b));
        assertThat(strings, one(1));
        assertThat(view(), containsInAnyOrder(a));
        assertThat("reason", items, containsInAnyOrder(a));
    }
}

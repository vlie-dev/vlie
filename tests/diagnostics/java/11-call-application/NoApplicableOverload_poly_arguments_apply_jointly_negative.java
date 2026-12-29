//! tests: J11002 poly-arguments-apply-jointly
//! expect: none
//! verdict: javac 27.0.1.1 accept h=91d1fdb933ff0bf0
// Two generic calls passed to an overloaded generic method apply when solved
// with it (JLS 18.5.1, 18.5.2): `T` is the collected `List<HistoricalBuild>`,
// and `contains`'s `E` grows from `FreeStyleBuild` to `HistoricalBuild`,
// which neither call's type alone shows (jenkins' `HistoryPageFilterTest`).
import java.util.List;
import java.util.stream.Collectors;

class JointApplicability {
    interface Matcher<T> {}

    static <T> void assertThat(T actual, Matcher<? super T> matcher) {}

    static <T> void assertThat(String reason, T actual, Matcher<? super T> matcher) {}

    static void assertThat(String reason, boolean assertion) {}

    @SafeVarargs
    static <E> Matcher<Iterable<? extends E>> contains(E... items) {
        return null;
    }

    interface HistoricalBuild {}

    static class FreeStyleBuild implements HistoricalBuild {}

    static class Entry<T> {
        T getEntry() {
            return null;
        }
    }

    void run(List<Entry<HistoricalBuild>> runs, FreeStyleBuild build1, FreeStyleBuild build2) {
        assertThat(runs.stream().map(Entry::getEntry).collect(Collectors.toList()), contains(build2, build1));
        assertThat(runs.stream().map(Entry::getEntry).collect(Collectors.toList()), contains(build1));
    }
}

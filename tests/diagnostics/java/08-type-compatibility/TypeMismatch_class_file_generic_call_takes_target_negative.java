//! tests: J08001 class-file-generic-call-takes-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d8e189931b4d6110
import java.util.List;
import java.util.Set;
import java.util.stream.Collector;
import java.util.stream.Collectors;
import java.util.stream.Stream;

class Gather {
    interface Base {}

    static final class Impl implements Base {
        Impl(String name) {}
    }

    static <T> Collector<T, ?, List<T>> listing() {
        return Collectors.toList();
    }

    List<CharSequence> plain(Stream<String> names) {
        return names.collect(Collectors.toList());
    }

    List<Base> mapped(List<String> names) {
        return names.stream().map(n -> new Impl(n)).collect(Collectors.toList());
    }

    Set<Base> asSet(List<String> names) {
        return names.stream().filter(n -> !n.isEmpty()).map(Impl::new).collect(Collectors.toSet());
    }

    List<CharSequence> sourceCollector(Stream<String> names) {
        List<CharSequence> gathered = names.collect(listing());
        return gathered;
    }
}

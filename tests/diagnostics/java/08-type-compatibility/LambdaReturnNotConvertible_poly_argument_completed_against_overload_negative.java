//! tests: J08009 poly-argument-completed-against-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7925f704f736158a
import java.util.List;
import java.util.function.Supplier;
import java.util.stream.Stream;

class CompletedFits {
    void take(Stream<Supplier<String>> s) {}

    void take(String s) {}

    void take(Integer i) {}

    // Completed against the chosen `take`, each lambda returns a String,
    // and a block body that names its parameter keeps its local's type.
    void m(List<String> names) {
        take(names.stream().map(n -> () -> "x"));
        take(names.stream().map(n -> () -> n));
        take(names.stream().map(n -> {
            String upper = n.toUpperCase();
            return () -> upper;
        }));
    }
}

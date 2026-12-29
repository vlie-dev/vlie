//! tests: J08009 nested-call-not-retyped-against-its-own-guess
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ca1eec46dec10329
// `toMap`'s variables and `collect`'s join one inference context, so the
// nested call is never retyped against an outer target built from its own
// first answer, and `v -> v` keeps a `String` parameter (micronaut's
// `PackageElementVisitorProcessor`).
import java.util.Map;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.Stream;

class NestedCallNotRetypedAgainstItsOwnGuess {
    void merge(Stream<String> stream) {
        stream.collect(Collectors.toMap(Object::getClass, v -> v, (a, b) -> a));
    }

    void plain(Stream<String> stream) {
        stream.collect(Collectors.toMap(Object::getClass, v -> v));
    }

    void identity(Stream<String> stream) {
        stream.collect(Collectors.toMap(Object::getClass, Function.identity(), (a, b) -> a));
    }

    Map<Class<? extends String>, String> target(Stream<String> stream) {
        return stream.collect(Collectors.toMap(String::getClass, v -> v.trim(), (a, b) -> a));
    }
}

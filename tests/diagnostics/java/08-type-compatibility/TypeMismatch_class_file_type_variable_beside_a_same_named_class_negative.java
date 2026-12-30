//! tests: J08001 class-file-type-variable-beside-a-same-named-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=24f720f06273fcaf
import java.util.Optional;
import java.util.stream.Stream;

class T {
    String returned(Optional<String> o) {
        return o.orElseThrow(IllegalStateException::new);
    }

    int parameter(Optional<String> o) {
        return o.map(s -> s.length()).orElse(0);
    }

    Stream<Integer> both(Stream<String> s) {
        return s.map(x -> x.length());
    }
}

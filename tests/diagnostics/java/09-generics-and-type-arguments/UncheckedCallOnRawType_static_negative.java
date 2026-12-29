//! tests: J09013 static-call-through-class-name
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=cce99c8a956c9a87
import java.time.Duration;
import java.util.Optional;

class Box<T> {
    // The method's own `T` shadows the class's.
    static <T> Box<T> of(T value) {
        return new Box<T>();
    }
}

class Calls {
    @SuppressWarnings({"rawtypes", "static"})
    Box<String> run(Box raw) {
        Optional<String> text = Optional.of("x");
        Box<String> other = raw.of("y");
        return Box.of("z");
    }

    Optional<Duration> wrap(long millis) {
        return Optional.of(Duration.ofMillis(millis));
    }
}

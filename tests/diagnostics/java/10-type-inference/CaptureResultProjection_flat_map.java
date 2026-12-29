//! expect: none
//! verdict: javac 27.0.1.1 accept h=4944dcc9cfc87ba7
import java.util.*;
import java.util.stream.*;

class A {
    static <T> Stream<? extends T> stream(T t) { return Stream.of(t); }
    static <T> Optional<? extends T> optional(T t) { return Optional.of(t); }
    void streams(List<String> s) { s.stream().flatMap(A::stream).forEach(System.out::println); }
    void optionals(Optional<String> s) { s.flatMap(A::optional).ifPresent(System.out::println); }
}

//! tests: J10002 varargs-constructor-ref-same-arity
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4a18ea9b160b79c5
import java.util.Arrays;
import java.util.List;
import java.util.stream.Collectors;
class VarargsCtorRef {
    static class Event {
        Event(String... msgs) {}
    }
    List<Event> make(String[] msgs) {
        return Arrays.stream(msgs).map(Event::new).collect(Collectors.toList());
    }
}

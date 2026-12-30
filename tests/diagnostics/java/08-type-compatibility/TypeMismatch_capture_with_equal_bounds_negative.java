//! tests: J08001 capture-with-equal-bounds
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4b86523080756ff2
// A capture whose upper and lower bounds are one type is that type, as
// javac's `Types.capture` makes it, so a `List<? super Object>` is a
// `List<Object>`, read directly and through a generic call (REQ-6890).
// rxjava's `Subscriber<Object> subscriber = ref.get()` for an
// `AtomicReference<Subscriber<? super Object>>` is the shape.
import java.util.List;
import java.util.concurrent.atomic.AtomicReference;

class Captures {
    void use(AtomicReference<List<? super Object>> ref, List<? super Object> direct) {
        List<Object> viaCall = ref.get();
        List<Object> viaLocal = direct;
    }
}

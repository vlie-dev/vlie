//! tests: J08001 lambda-result-of-receiver-capture
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3841f8db61f94e13
// `counts` is captured once for the call, so `V` is one capture: the lambda
// returns its `value`, of that capture, where the formal wants `? extends`
// the same one, and the check must not meet it with a fresh capture.
import java.util.List;
import java.util.Map;

class Counts {
    static void run(Map<String, ? extends Number> counts, List<? extends Number> values) {
        counts.computeIfPresent("a", (key, value) -> value);
        values.removeIf(value -> value.intValue() > 0);
    }
}

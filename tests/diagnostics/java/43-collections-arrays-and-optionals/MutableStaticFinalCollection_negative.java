//! tests: J43006 mutated-or-immutable
//! expect: none
//! enable: J43006
//! verdict: javac 25.0.5 accept h=e072fdcd3c3f376e
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

class MutableStaticFinalCollection_negative {
    // Filled in a static initializer.
    static final List<String> FILLED = new ArrayList<>();
    static {
        FILLED.add("a");
    }

    // Mutated through a qualified name.
    static final Map<String, Integer> COUNTS = new HashMap<>();

    // Already unmodifiable.
    static final List<String> FROZEN = Collections.unmodifiableList(new ArrayList<>());

    // Not static, and not final.
    final List<String> instance = new ArrayList<>();
    static List<String> reassigned = new ArrayList<>();

    // Handed out, where the receiver may change it.
    static final List<String> ESCAPED = new ArrayList<>();

    void record() {
        MutableStaticFinalCollection_negative.COUNTS.put("a", 1);
    }

    List<String> escaped() {
        return ESCAPED;
    }
}

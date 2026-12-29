//! tests: J43006 mutated-or-immutable
//! expect: none
//! enable: J43006
//! verdict: javac 27.0.1.1 accept h=5f2b60da98b44892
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

    // A local of the same name makes a use the check can't tell apart.
    static final List<String> SHADOWED = new ArrayList<>();

    // A double-brace initializer has a class body.
    static final List<String> BRACES = new ArrayList<>() {
        {
            add("a");
        }
    };

    // A factory result is already immutable.
    static final List<String> FACTORY = List.of("a");

    int shadow() {
        List<String> SHADOWED = new ArrayList<>();
        SHADOWED.add("a");
        return SHADOWED.size();
    }

    void record() {
        MutableStaticFinalCollection_negative.COUNTS.put("a", 1);
    }

    List<String> escaped() {
        return ESCAPED;
    }
}

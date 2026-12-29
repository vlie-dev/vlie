//! tests: J43006 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0720cbadbd22fc9f
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

class MutableStaticFinalCollection {
    static final List<String> NAMES = new ArrayList<>();
    static final Map<String, Integer> COUNTS = new HashMap<>();

    int count() {
        return NAMES.size() + COUNTS.get("a");
    }

    // Looping over a constant reads it.
    static final List<String> LOOPED = new ArrayList<>();

    void loop() {
        for (String s : LOOPED) {
            System.out.println(s);
        }
    }

    static final List<String> EACH = new ArrayList<>();

    void each() {
        EACH.forEach(s -> {});
    }
}

interface Constants {
    // An interface field is implicitly static and final.
    List<String> CONST = new ArrayList<>();
}

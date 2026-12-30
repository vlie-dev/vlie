//! enable: J43006
//! verdict: javac 27.0.1.1 accept h=d163e711e09ef8bd
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

class MutableStaticFinalCollection {
    static final List<String> NAMES = new ArrayList<>(); //~ J43006 unmutated-static-final-collection
    static final Map<String, Integer> COUNTS = new HashMap<>(); //~ J43006 unmutated-static-final-collection

    int count() {
        return NAMES.size() + COUNTS.get("a");
    }

    // Looping over a constant reads it.
    static final List<String> LOOPED = new ArrayList<>(); //~ J43006 unmutated-static-final-collection

    void loop() {
        for (String s : LOOPED) {
            System.out.println(s);
        }
    }

    static final List<String> EACH = new ArrayList<>(); //~ J43006 unmutated-static-final-collection

    void each() {
        EACH.forEach(s -> {});
    }
}

interface Constants {
    // An interface field is implicitly static and final.
    List<String> CONST = new ArrayList<>(); //~ J43006 unmutated-static-final-collection
}

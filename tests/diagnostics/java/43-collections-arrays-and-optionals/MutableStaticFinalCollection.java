//! enable: J43006
//! verdict: javac 25.0.5 accept h=2d08308f0f886d6c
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
}

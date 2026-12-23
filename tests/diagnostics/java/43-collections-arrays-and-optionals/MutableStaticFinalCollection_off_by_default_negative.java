//! tests: J43006 off-by-default
//! expect: none
//! verdict: javac 25.0.5 accept h=f5014254bee12c4a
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
}

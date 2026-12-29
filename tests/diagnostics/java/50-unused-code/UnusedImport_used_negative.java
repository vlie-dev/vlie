//! tests: J50001 import-used
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5152a2529f817a7c
// Each import's name appears in a type, a call or a qualifier, so none is
// unused.
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import static java.lang.Math.max;

class Checks {
    List<String> names() {
        List<String> out = new ArrayList<>();
        Collections.sort(out);
        return out;
    }

    int bigger(int a, int b) {
        return max(a, b);
    }
}

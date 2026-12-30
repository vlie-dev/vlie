//! tests: J09013 non-generic-method-or-typed-receiver
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=80a101f3e01ff071
import java.util.List;

class Calls {
    @SuppressWarnings("rawtypes")
    void run(List raw, List<String> typed) {
        int size = raw.size();
        raw.clear();
        typed.add("x");
    }
}

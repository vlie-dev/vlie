//! tests: J09011 checked-or-wildcard-target
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=46e0f9428f159bc9
import java.util.List;

class Lists {
    @SuppressWarnings("rawtypes")
    void run(List raw, List<String> typed) {
        List<?> any = raw;
        List<String> same = typed;
        List plain = typed;
        Object anything = raw;
    }
}

//! tests: J09020 safe-instanceof-tests
//! expect: none
//! verdict: javac 27.0.1.1 accept h=99d2526af4ac8884
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

class Inspector {
    boolean test(Object o, Collection<String> strings) {
        return o instanceof List<?> wild
                && strings instanceof List<String> list
                && o instanceof ArrayList
                && o instanceof String;
    }
}

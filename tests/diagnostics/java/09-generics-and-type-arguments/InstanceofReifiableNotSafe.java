//! tests: J09020 unchecked-instanceof-test
//! verdict: javac 27.0.1.1 reject h=c11b5be52533a2e1 compiler.err.instanceof.reifiable.not.safe@8:16 compiler.err.instanceof.reifiable.not.safe@13:16
import java.util.List;
import java.util.Map;

class Inspector {
    boolean test(Object o) {
        return o instanceof List<String> l;
//~^ J09020 unchecked-instanceof-test
    }

    boolean plain(Object o) {
        return o instanceof Map<String, Integer>;
//~^ J09020 unchecked-instanceof-test
    }
}

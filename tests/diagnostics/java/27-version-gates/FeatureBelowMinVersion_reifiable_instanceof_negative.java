//! release: 15
//! tests: J27014 reifiable-instanceof
//! expect: none
//! verdict: javac 27.0.1.1 accept h=918e14258c31b278
// A raw type and a wildcard parameterization are reifiable, which every
// release tests with `instanceof`.
import java.util.List;

class Tests {
    Object value;

    boolean raw() {
        return value instanceof List;
    }

    boolean wildcard() {
        return value instanceof List<?>;
    }
}

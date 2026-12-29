//! tests: J03007 import-names-another-package-type-than-none-in-file
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fd4aec5297df3b2d
import java.util.Map;

class Mapping {
    Map<String, String> values;
}

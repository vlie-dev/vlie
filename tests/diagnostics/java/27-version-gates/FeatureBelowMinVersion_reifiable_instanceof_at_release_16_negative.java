//! release: 16
//! tests: J27014 non-reifiable-instanceof-at-release-16
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f7d30635bc7742c4
import java.util.List;

class Tests {
    List<String> items;

    boolean strings() {
        return items instanceof List<String>;
    }
}

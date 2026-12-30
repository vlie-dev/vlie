//! release: 21
//! tests: J27014 unconditional-instanceof-pattern-at-release-21
//! expect: none
//! verdict: javac 27.0.1.1 accept h=75eecb01127a30a3
import java.util.ArrayList;
import java.util.List;

class Patterns {
    int length(String text) {
        if (text instanceof String same) {
            return same.length();
        }
        return 0;
    }

    int size(ArrayList<String> items) {
        if (items instanceof List<String> list) {
            return list.size();
        }
        return 0;
    }
}

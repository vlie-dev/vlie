//! release: 17
//! tests: J27014 conditional-instanceof-pattern
//! expect: none
//! verdict: javac 27.0.1.1 accept h=33070427110295d9
import java.util.Collection;
import java.util.List;

class Patterns {
    int narrow(Object value) {
        if (value instanceof String text) {
            return text.length();
        }
        return 0;
    }

    int size(Collection<String> items) {
        if (items instanceof List<String> list) {
            return list.size();
        }
        return 0;
    }

    <T extends CharSequence> int generic(T value) {
        if (value instanceof String text) {
            return text.length();
        }
        return value instanceof StringBuilder ? 1 : 0;
    }
}

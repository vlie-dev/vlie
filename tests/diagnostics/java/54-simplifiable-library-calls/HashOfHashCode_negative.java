//! tests: J54004 other-hash-argument
//! expect: none
//! enable: J54004
//! verdict: javac 27.0.1.1 accept h=0b28fa4285618d56
import java.util.Objects;

class HashOfHashCode_negative {
    String name;
    int count;

    int several(Object value) {
        return Objects.hash(value.hashCode(), count);
    }

    int mixed(Object value) {
        return Objects.hash(count, value.hashCode());
    }

    int plain(Object value) {
        return Objects.hash(value);
    }

    int nullSafe(Object value) {
        return Objects.hashCode(value);
    }

    int other(Object value) {
        return Objects.hash(value.toString());
    }

    int shadowed(Object value) {
        return Local.hash(value.hashCode());
    }

    static class Local {
        static int hash(Object... values) {
            return 0;
        }
    }
}

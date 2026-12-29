//! tests: J54004 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=14d4728f6e8b0c81
import java.util.Objects;

class HashOfHashCode {
    int field(Object value) {
        return Objects.hash(value.hashCode());
    }
}

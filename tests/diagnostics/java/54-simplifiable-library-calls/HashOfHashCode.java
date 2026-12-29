//! enable: J54004
//! verdict: javac 27.0.1.1 accept h=67d2703b2d337940
import java.util.Objects;

class HashOfHashCode {
    String name;

    int field() {
        return Objects.hash(name.hashCode()); //~ J54004 hash-of-hash-code
    }

    int own() {
        return Objects.hash(hashCode()); //~ J54004 hash-of-hash-code
    }

    int local(Object value) {
        return Objects.hash(value.hashCode()); //~ J54004 hash-of-hash-code
    }

    int qualified(String value) {
        return java.util.Objects.hash(value.hashCode()); //~ J54004 hash-of-hash-code
    }
}

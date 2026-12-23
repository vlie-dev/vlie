//! tests: J43001 off-by-default
//! expect: none
//! verdict: javac 25.0.5 accept h=04b0f631e05d1e4a
import java.util.Optional;

class OptionalAsFieldOrParameterType {
    Optional<String> name;

    OptionalAsFieldOrParameterType(Optional<String> name) {
        this.name = name;
    }

    void rename(Optional<String> next) {
        name = next;
    }
}

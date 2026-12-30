//! tests: J43001 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f5e73038447575e1
import java.util.Optional;

class OptionalAsFieldOrParameterType {
    Optional<String> name;

    OptionalAsFieldOrParameterType(Optional<String> name) {
        this.name = name;
    }

    void rename(Optional<String> next) {
        name = next;
    }

    // Only the variable without dimensions is an Optional.
    Optional<String> plain, many[];
}

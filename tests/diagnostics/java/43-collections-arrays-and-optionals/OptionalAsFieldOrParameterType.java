//! enable: J43001
//! verdict: javac 25.0.5 accept h=37ac809f51b31bba
import java.util.Optional;

class OptionalAsFieldOrParameterType {
    Optional<String> name; //~ J43001 optional-field-or-parameter

    OptionalAsFieldOrParameterType(Optional<String> name) { //~ J43001 optional-field-or-parameter
        this.name = name;
    }

    void rename(Optional<String> next) { //~ J43001 optional-field-or-parameter
        name = next;
    }

    // Only the variable without dimensions is an Optional.
    Optional<String> plain, many[]; //~ J43001 optional-field-or-parameter
}

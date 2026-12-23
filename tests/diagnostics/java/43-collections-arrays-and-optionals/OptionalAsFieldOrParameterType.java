//! enable: J43001
//! verdict: javac 25.0.5 accept h=a76a8867c61b484d
import java.util.Optional;

class OptionalAsFieldOrParameterType {
    Optional<String> name; //~ J43001 optional-field-or-parameter

    OptionalAsFieldOrParameterType(Optional<String> name) { //~ J43001 optional-field-or-parameter
        this.name = name;
    }

    void rename(Optional<String> next) { //~ J43001 optional-field-or-parameter
        name = next;
    }
}

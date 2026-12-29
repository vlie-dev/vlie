//! enable: J43004
//! verdict: javac 27.0.1.1 accept h=4f81cd17e0439acd
import java.util.Optional;

class NestedOptionalType {
    Optional<Optional<String>> field; //~ J43004 optional-of-optional

    Optional<Optional<Integer>> method() { //~ J43004 optional-of-optional
        return Optional.empty();
    }
}

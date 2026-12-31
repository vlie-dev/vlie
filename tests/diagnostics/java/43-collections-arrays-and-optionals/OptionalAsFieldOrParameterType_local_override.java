//! enable: J43001
//! verdict: javac 27.0.1.1 accept h=c947d94dd9583480
import java.util.Optional;

class Outer {
    void run() {
        abstract class Base {
            abstract void put(Optional<String> value); //~ J43001 optional-field-or-parameter
        }

        class Local extends Base {
            void put(Optional<String> value) {}
        }
    }
}

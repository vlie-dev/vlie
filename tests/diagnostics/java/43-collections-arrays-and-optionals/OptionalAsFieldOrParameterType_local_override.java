//! enable: J43001
//! verdict: javac 27.0.1.1 accept h=83b751270b1c9738
import java.util.Optional;

class Outer {
    interface Contract {
        void configure(Optional<Status> value); //~ J43001 optional-field-or-parameter
    }

    enum Status implements Contract {
        ;

        public void configure(Status this, Optional<Status> value) {}
    }

    void run() {
        abstract class Base {
            abstract void put(Optional<String> value); //~ J43001 optional-field-or-parameter
        }

        class Local extends Base {
            void put(Local this, Optional<String> value) {}
        }
    }
}

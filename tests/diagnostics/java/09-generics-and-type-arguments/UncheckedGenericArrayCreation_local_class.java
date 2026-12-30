//! tests: J09016 local-class-member
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=15b6926924b5a85a compiler.warn.unchecked.generic.array.creation@13:21 compiler.warn.unchecked.generic.array.creation@15:21
import java.util.List;

class Calls {
    void run(List<String> a) {
        class Local {
            @SuppressWarnings("unchecked")
            void each(List<String>... ls) {}

            void again() {
                each(a, a);
                //~^ J09016 local-class-member
                each();
                //~^ J09016 local-class-member
            }
        }
    }
}

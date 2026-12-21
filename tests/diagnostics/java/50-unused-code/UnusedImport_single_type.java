//! tests: J50001 single-type-import-unused
//! verdict: javac 25.0.5 accept h=6f47ebba160633bc
// A single-type import whose name nothing in the file spells.
import java.util.List;
//~^ J50001

class Checks {
    int size() {
        return 0;
    }
}

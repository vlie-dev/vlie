//! tests: J50001 import-used-in-comment
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e4d5ade59cb7d3c0
// Only a Javadoc link reads the import, which still counts as a use.
import java.util.List;

/** Holds values, as a {@link List} would. */
class Checks {
    int count() {
        return 0;
    }
}

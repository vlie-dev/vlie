//! tests: J50001 on-demand-import
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f1663f93de69a633
// An on-demand import brings names no token check can see, so it never
// fires, even when nothing it brings is used.
import java.util.*;

class Checks {
    int count() {
        return 0;
    }
}

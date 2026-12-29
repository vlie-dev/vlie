//! tests: J29006 needed-arguments
//! expect: none
//! xlint: -XDfind=method
//! verdict: javac 27.0.1.1 accept h=22405e1bab6b0092
import java.util.Collections;

class Calls {
    <Z> Z same(Z z) {
        return z;
    }

    void run() {
        int n = this.<String>same(null).length();
        int m = Collections.<String>emptyList().get(0).length();
        Object inferred = same("");
    }
}

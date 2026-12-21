//! processors: lombok
//! verdict: javac 25.0.5 reject h=0e2ebb9d02d7d1d7 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@14:17 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@26:16
// ===== file: lombok/experimental/Helper.java =====
package lombok.experimental;
public @interface Helper {}
// ===== file: p/H.java =====
package p;

import lombok.experimental.Helper;

// A call before the @Helper class, or outside its block, finds nothing.
class H {
    int run(int x) {
        int c = bar(1);
//~^ J06005 lombok-helper-out-of-reach
        @Helper
        class Hx {
            int bar(int a) {
                return a + x;
            }
        }
        return c + bar(2);
    }

    int other() {
        return bar(3);
//~^ J06005 lombok-helper-out-of-reach
    }
}

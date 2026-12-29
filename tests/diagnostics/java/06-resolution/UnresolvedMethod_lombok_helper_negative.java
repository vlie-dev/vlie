//! tests: J06005 lombok-helper-methods-resolve
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=70347231305cbfcc
// ===== file: lombok/experimental/Helper.java =====
package lombok.experimental;
public @interface Helper {}
// ===== file: p/H.java =====
package p;

import lombok.experimental.Helper;

// A @Helper local class lends its methods to the unqualified calls after it
// in its block: in a nested block, a lambda and an anonymous class, and
// over the enclosing class's own method of the same name.
class H {
    static int foo() {
        return 1;
    }

    String run(int x) {
        @Helper
        class Hx {
            String foo() {
                return "helper";
            }

            int bar(int a) {
                return a + x;
            }
        }
        String a = foo();
        int b = bar(2);
        if (x > 0) {
            b += bar(3);
        }
        Runnable r = () -> bar(1);
        Object o = new Object() {
            int q() {
                return bar(4);
            }
        };
        return a + b + r + o;
    }
}

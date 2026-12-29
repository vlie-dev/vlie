//! tests: J50001 off-by-path-override
//! lint-override: src/test/** java/unused=off J50002=warning
//! lint-override: src/main/** J50002=off
//! verdict: javac 27.0.1.1 accept h=a9f54f69558c4962
// ===== file: src/main/java/p/Helper.java =====
package p;

public class Helper {}
// ===== file: src/test/java/q/Overridden.java =====
package q;

import p.Helper;

class Overridden {
    void run() {
        int count = 1;
        //~^ J50002 on-by-path-override
    }
}

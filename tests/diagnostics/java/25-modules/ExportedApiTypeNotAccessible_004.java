//! tests: J25020 documented-annotation-not-public
//! xlint: exports
//! verdict: javac 25.0.5 accept h=1a6f3c432fbe9431 compiler.warn.leaks.not.accessible(-,kindname.class)@19:6
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/api/Doc.java =====
package m.api;

import java.lang.annotation.Documented;

@Documented
@interface Doc {}
// ===== file: m/m/api/W.java =====
package m.api;

public class W {
    @Doc
    //~^ J25020 documented-annotation-not-public
    public void run() {}
}

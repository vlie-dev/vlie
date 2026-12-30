//! tests: J25021 interface-enum-and-final-class-members
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=2ecf3ee85df4a5c0 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@18:15 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@21:9 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@23:9 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@25:17 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@30:16 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@34:16
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {}
// ===== file: m/m/api/Members.java =====
package m.api;

import m.internal.I;

public final class Members {
    protected I kept;
    //~^ J25021 interface-enum-and-final-class-members
    public interface Api {
        I get();
        //~^ J25021 interface-enum-and-final-class-members
        I CONSTANT = null;
        //~^ J25021 interface-enum-and-final-class-members
        default I fallback() { return null; }
        //~^ J25021 interface-enum-and-final-class-members
    }
    public enum Kind {
        ONE;
        public I value() { return null; }
        //~^ J25021 interface-enum-and-final-class-members
    }
    protected static class Prot {
        public I field;
        //~^ J25021 interface-enum-and-final-class-members
    }
}

//! tests: J25021 record-members
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=08e5ffa86d737103 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@17:19 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@20:12 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@22:16
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {}
// ===== file: m/m/api/Rec.java =====
package m.api;

import m.internal.I;

public record Rec(I a, int b) {
    //~^ J25021 record-members
    public Rec {}
    public I a() { return a; }
    //~^ J25021 record-members
    public Rec(I a) { this(a, 0); }
    //~^ J25021 record-members
}

//! tests: J28001 ampersand-starts-no-entity
//! options: -Xdoclint:syntax -Xdoclint/package:p.selected
//! verdict: javac 27.0.1.1 reject h=05a7f1c4d3b2d6f0 compiler.err.dc.bad.entity@14:10
// ===== file: C.java =====
package model.ty\u200Bpe;
public class \u0043 {
    public C() {}
    public static int f\u200Bo;
}
// ===== file: Use.java =====
package p.\u0073e\u200Blected;
import model.ty\u200Bpe.\u0043;
import static model.type.\u0043.f\u200Bo;
/** Fish & chips. */
//~^ J28001 ampersand-starts-no-entity
class Use {
    \u0043 value;
    int read() { return f\u200Bo; }
}

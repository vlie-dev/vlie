//! tests: J28001 ampersand-starts-no-entity
//! expect: none
//! options: -Xdoclint:syntax -Xdoclint/package:p.*,-p.selected
//! verdict: javac 27.0.1.1 accept h=a692b4c50839ea72
// ===== file: C.java =====
package model.ty​pe;
public class \u0043 {
    public C() {}
    public static int f​o;
}
// ===== file: Use.java =====
package p.\u0073e​lected;
import model.ty​pe.\u0043;
import static model.type.\u0043.f​o;
/** Fish & chips. */
class Use {
    \u0043 value;
    int read() { return f​o; }
}

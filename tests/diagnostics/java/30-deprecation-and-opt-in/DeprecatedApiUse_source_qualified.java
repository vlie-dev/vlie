//! tests: J30002 use-of-deprecated-member-or-type
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=b2d28883e405f762 compiler.warn.has.been.deprecated@13:6
// ===== file: p/Old.java =====
package p;
@java.lang.Deprecated public class Old {}
// ===== file: p/Current.java =====
package p;
public class Current {}
// ===== file: use/Use.java =====
package use;
class Use {
    p.Old old;
    //~^ J30002 use-of-deprecated-member-or-type
    p.Current current;
}

//! tests: J30002 use-of-deprecated-member-or-type
//! varies: enables deprecation warnings via javac's -deprecation alias
//! options: -deprecation
//! verdict: javac 27.0.1.1 accept h=bf252c17a8f522f1 compiler.warn.has.been.deprecated@17:15
// ===== file: p/Legacy.java =====
package p;

public class Legacy {
    @Deprecated
    public static void old() {}
}
// ===== file: p/Use.java =====
package p;

class Use {
    void run() {
        Legacy.old();
        //~^ J30002 use-of-deprecated-member-or-type
    }
}

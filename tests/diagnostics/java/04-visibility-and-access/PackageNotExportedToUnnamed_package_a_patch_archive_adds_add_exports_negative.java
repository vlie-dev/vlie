//! source: 25
//! options: --add-exports java.base/newpkg=ALL-UNNAMED
//! tests: J04010 package-a-patch-archive-adds-exported-by-add-exports
//! expect: none
//! verdict: javac 25.0.5 accept h=2035b326fbd94c12
// ===== file: patcharchive/java.base/newpkg/Extra.java =====
// The archive patches package `newpkg` into `java.base`, and `--add-exports`
// exports it from there to the unnamed module.
package newpkg;

public class Extra {
    public static Extra get() {
        return null;
    }
}
// ===== file: Use.java =====
import newpkg.Extra;
import newpkg.*;

class Use {
    Object extra = newpkg.Extra.get();
}

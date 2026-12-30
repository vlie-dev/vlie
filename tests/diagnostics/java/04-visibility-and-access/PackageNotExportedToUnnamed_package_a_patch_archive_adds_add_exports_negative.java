//! source: 27
//! options: --add-exports java.base/newpkg=ALL-UNNAMED
//! tests: J04010 package-a-patch-archive-adds-exported-by-add-exports
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cef57fccdbba1d1d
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

//! source: 25
//! tests: J04010 package-a-patch-archive-adds-to-a-module
//! verdict: javac 25.0.5 reject h=e104e88e68212c86 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.from.unnamed,-)@15:8 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.from.unnamed,-)@17:8 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.from.unnamed,-)@21:20
// ===== file: patcharchive/java.base/newpkg/Extra.java =====
// The archive patches package `newpkg` into `java.base`, whose descriptor
// neither lists nor exports it, so the unnamed module can't see it.
package newpkg;

public class Extra {
    public static Extra get() {
        return null;
    }
}
// ===== file: Use.java =====
import newpkg.Extra;
//~^ J04010 package-a-patch-archive-adds-to-a-module
import newpkg.*;
//~^ J04010 package-a-patch-archive-adds-to-a-module

class Use {
    Object extra = newpkg.Extra.get();
    //~^ J04010 package-a-patch-archive-adds-to-a-module
}

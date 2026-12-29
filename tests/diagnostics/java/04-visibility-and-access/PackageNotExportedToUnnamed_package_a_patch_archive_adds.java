//! source: 27
//! tests: J04010 package-a-patch-archive-adds-to-a-module
//! verdict: javac 27.0.1.1 reject h=f6db681c48795b3c compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.from.unnamed,-)@15:8 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.from.unnamed,-)@17:8 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.from.unnamed,-)@21:20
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

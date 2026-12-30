//! tests: J04009 star-import-of-module-path-package-not-read
//! verdict: javac 27.0.1.1 reject h=58936a5e54efb46f compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@13:8
// ===== file: modulepath/lib/module-info.java =====
// Nothing but the unresolved module `lib` holds package `p`.
module lib {
    exports p;
}
// ===== file: modulepath/lib/p/Lib.java =====
package p;

public class Lib {}
// ===== file: Use.java =====
import p.*;
//~^ J04009 star-import-of-module-path-package-not-read

class Use {}

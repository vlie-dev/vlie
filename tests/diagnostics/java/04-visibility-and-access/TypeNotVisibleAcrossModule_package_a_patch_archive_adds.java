//! source: 25
//! tests: J04002 package-a-patch-archive-adds-to-a-module-read
//! verdict: javac 25.0.5 reject h=3ac4068ab742387c compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported,-)@15:8
// ===== file: patcharchive/java.base/newpkg/Extra.java =====
// The archive patches package `newpkg` into `java.base`, which module `m`
// reads, but `java.base` doesn't export the package to it.
package newpkg;

public class Extra {}
// ===== file: m/module-info.java =====
module m {}
// ===== file: m/m/Use.java =====
package m;

import newpkg.Extra;
//~^ J04002 package-a-patch-archive-adds-to-a-module-read

class Use {
    Extra extra;
}

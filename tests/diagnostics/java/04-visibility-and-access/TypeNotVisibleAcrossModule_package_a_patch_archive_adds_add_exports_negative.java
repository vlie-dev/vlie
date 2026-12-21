//! source: 25
//! options: --add-exports java.base/newpkg=m
//! tests: J04002 package-a-patch-archive-adds-exported-by-add-exports
//! expect: none
//! verdict: javac 25.0.5 accept h=f043e8cb8e4bc260
// ===== file: patcharchive/java.base/newpkg/Extra.java =====
// The archive patches package `newpkg` into `java.base`, and `--add-exports`
// exports it from there to module `m`.
package newpkg;

public class Extra {}
// ===== file: m/module-info.java =====
module m {}
// ===== file: m/m/Use.java =====
package m;

import newpkg.Extra;

class Use {
    Extra extra;
}

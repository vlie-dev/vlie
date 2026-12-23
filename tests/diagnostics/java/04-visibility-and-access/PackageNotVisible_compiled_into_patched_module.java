//! source: 25
//! tests: J04003 source-compiled-into-patched-module
//! verdict: javac 25.0.5 reject h=eb18d6bac21035ee compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@14:9
// ===== file: patchmodule/java.base/java/lang/Marker.java =====
// Patching one source into java.base compiles every source of the
// compilation into java.base, which doesn't read java.sql.
package java.lang;

public class Marker {}
// ===== file: use/Use.java =====
package use;

class Use {
    java.sql.Connection connection;
    //~^ J04003 source-compiled-into-patched-module
}

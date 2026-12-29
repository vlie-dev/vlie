//! source: 27
//! tests: J04010 source-compiled-into-patched-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=81ca259e9d6fbf41
// ===== file: patchmodule/java.base/java/lang/Marker.java =====
// Patching one source into java.base compiles every source of the
// compilation into java.base, so `Use` reads java.base's own sun.nio.ch.
package java.lang;

public class Marker {}
// ===== file: use/Use.java =====
package use;

class Use {
    sun.nio.ch.DirectBuffer buffer;
}

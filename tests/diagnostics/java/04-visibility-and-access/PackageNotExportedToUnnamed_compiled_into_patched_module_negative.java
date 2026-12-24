//! source: 25
//! tests: J04010 source-compiled-into-patched-module
//! expect: none
//! verdict: javac 25.0.5 accept h=5e7fff719996a416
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

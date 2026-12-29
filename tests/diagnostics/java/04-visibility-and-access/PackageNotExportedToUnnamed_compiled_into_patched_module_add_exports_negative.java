//! source: 27
//! options: --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04010 source-compiled-into-patched-module-with-add-exports
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b86da72a2a4866d4
// ===== file: patchmodule/java.base/java/lang/Marker.java =====
// The compilation compiles into java.base whatever the unnamed module is
// given, so `--add-exports` to it changes nothing for `Use`.
package java.lang;

public class Marker {}
// ===== file: use/Use.java =====
package use;

class Use {
    sun.nio.ch.DirectBuffer buffer;
}

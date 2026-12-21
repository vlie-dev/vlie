//! source: 25
//! tests: J04010 type-patched-by-another-compilation
//! expect: none
//! verdict: javac 25.0.5 accept h=becda10901aabf60
// ===== file: patchmodule/java.base/sun/nio/ch/Added.java =====
// MODULE: :lib ->
// Build module :lib patches a public class into java.base's sun.nio.ch,
// which java.base doesn't export. :app compiles apart, in the unnamed
// module, and reads :lib's classes from its class path, where `Added` is
// the unnamed module's own, so javac compiles the import.
package sun.nio.ch;

public class Added {}
// ===== file: use/Use.java =====
// MODULE: :app -> :lib
package use;

import sun.nio.ch.Added;

class Use {
    Added added;
}

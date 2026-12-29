//! tests: J04010 star-import-of-package-the-unnamed-module-declares
//! expect: none
//! verdict: javac 27.0.1.1 accept h=72be1b21c276d62c
// ===== file: sun/nio/ch/Local.java =====
// `java.base` holds `sun.nio.ch` without exporting it, but the unnamed
// module declares the package too, so `import sun.nio.ch.*` names its own.
package sun.nio.ch;

public class Local {}
// ===== file: Use.java =====
import sun.nio.ch.*;

class Use {
    Local local;
}

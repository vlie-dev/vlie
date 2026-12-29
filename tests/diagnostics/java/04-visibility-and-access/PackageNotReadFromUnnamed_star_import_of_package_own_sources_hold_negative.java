//! tests: J04009 star-import-of-package-the-unnamed-module-declares
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9bbb6cfc6038064b
// ===== file: modulepath/lib/module-info.java =====
// Module `lib` holds package `p` and the unnamed module doesn't resolve it,
// but the compilation's own sources declare `p` too, so `import p.*` names
// the unnamed module's own package.
module lib {
    exports p;
}
// ===== file: modulepath/lib/p/Lib.java =====
package p;

public class Lib {}
// ===== file: p/Local.java =====
package p;

public class Local {}
// ===== file: Use.java =====
import p.*;

class Use {
    Local local;
}

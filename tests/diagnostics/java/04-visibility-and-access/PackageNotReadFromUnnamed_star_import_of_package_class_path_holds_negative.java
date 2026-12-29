//! tests: J04009 star-import-of-package-the-class-path-holds
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2ba79831640cd7c7
// ===== file: modulepath/lib/module-info.java =====
// The unresolved module `lib` and a class-path JAR both hold package `p`,
// so `import p.*` names the class path's copy, the unnamed module's own.
module lib {
    exports p;
}
// ===== file: modulepath/lib/p/Lib.java =====
package p;

public class Lib {}
// ===== file: classpath/dep/p/Dep.java =====
package p;

public class Dep {}
// ===== file: Use.java =====
import p.*;

class Use {
    Dep dep;
}

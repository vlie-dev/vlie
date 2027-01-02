//! options: --limit-modules lib
//! tests: J25001 requires-module-path-module-within-limit-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=583608d174269dd2
// ===== file: modulepath/dep/module-info.java =====
module dep {
    exports dep;
}
// ===== file: modulepath/dep/dep/Dep.java =====
package dep;

public class Dep {
}
// ===== file: modulepath/lib/module-info.java =====
module lib {
    requires transitive dep;
}
// ===== file: m/module-info.java =====
module m {
    requires lib;
    requires transitive dep;
}

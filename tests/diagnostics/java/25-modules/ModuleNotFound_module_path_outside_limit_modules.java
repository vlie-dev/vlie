//! options: --limit-modules java.base --add-modules lib
//! tests: J25001 requires-module-path-module-outside-limit-modules
//! verdict: javac 27.0.1.1 reject h=2953d71b6b908b9f compiler.err.module.not.found@20:1
// `--add-modules lib` lets the compilation resolve `lib` and not what it
// requires.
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
    //~^ J25001 requires-module-path-module-outside-limit-modules
}

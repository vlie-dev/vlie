//! tests: J33023 two-path-modules-export-distinct-packages
//! options: --add-modules ALL-MODULE-PATH
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cbe7f7179e8593da
// ===== file: modulepath/lib1x/module-info.java =====
module lib1x {
    exports one;
}
// ===== file: modulepath/lib1x/one/Api1.java =====
package one;

public class Api1 {
}
// ===== file: modulepath/lib2x/module-info.java =====
module lib2x {
    exports two;
}
// ===== file: modulepath/lib2x/two/Api2.java =====
package two;

public class Api2 {
}
// ===== file: Use.java =====
class Use {
}

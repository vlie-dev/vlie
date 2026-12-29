//! tests: J33023 two-path-modules-export-one-package
//! options: --add-modules ALL-MODULE-PATH
//! compilation: J33023
//! verdict: javac 27.0.1.1 reject h=14ebdc265c9b3828 compiler.err.package.clash.from.requires.in.unnamed@0:0
// ===== file: modulepath/lib1x/module-info.java =====
module lib1x {
    exports exported;
}
// ===== file: modulepath/lib1x/exported/Api1.java =====
package exported;

public class Api1 {
}
// ===== file: modulepath/lib2x/module-info.java =====
module lib2x {
    exports exported;
}
// ===== file: modulepath/lib2x/exported/Api2.java =====
package exported;

public class Api2 {
}
// ===== file: Use.java =====
class Use {
}

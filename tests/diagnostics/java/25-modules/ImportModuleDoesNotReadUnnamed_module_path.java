//! tests: J25045 module-path-module-not-added
//! verdict: javac 27.0.1.1 reject h=9af14a8ba82e0ff1 compiler.err.import.module.does.not.read.unnamed@13:1
// ===== file: modulepath/api/module-info.java =====
module api {
    exports api;
}
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {
}
// ===== file: Use.java =====
import module api;
//~^ J25045 module-path-module-not-added

class Use {}

//! tests: J25045 module-path-without-jdk
//! workspace-classpath: no-jdk
//! compilation: J33062
//! verdict: javac 27.0.1.1 reject h=b937b9ed5c31fb46 compiler.err.import.module.does.not.read.unnamed@15:1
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
//~^ J25045 module-path-without-jdk

class Use {}

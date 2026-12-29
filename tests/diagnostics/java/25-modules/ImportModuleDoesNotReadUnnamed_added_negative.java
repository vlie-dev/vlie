//! options: --add-modules api
//! tests: J25045 module-path-module-added
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d642102f09ac02ec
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
import module java.sql;

class Use {}

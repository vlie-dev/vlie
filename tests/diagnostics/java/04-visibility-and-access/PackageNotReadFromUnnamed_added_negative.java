//! options: --add-modules api
//! tests: J04009 module-path-module-added
//! tests: J04010 package-exported-to-all
//! expect: none
//! verdict: javac 27.0.1.1 accept h=af3526b48ddfe50e
// ===== file: modulepath/api/module-info.java =====
module api {
    exports api;
}
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {
}
// ===== file: Use.java =====
import api.Api;

public class Use {
    Api first;
    api.Api second;
}

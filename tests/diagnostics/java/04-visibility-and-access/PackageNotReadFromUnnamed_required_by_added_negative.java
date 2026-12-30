//! options: --add-modules client
//! tests: J04009 module-required-by-added-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0bf87315e79e5b45
// ===== file: modulepath/api/module-info.java =====
module api {
    exports api;
}
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {
}
// ===== file: modulepath/client/module-info.java =====
module client {
    requires api;
}
// ===== file: Use.java =====
public class Use {
    api.Api api;
}

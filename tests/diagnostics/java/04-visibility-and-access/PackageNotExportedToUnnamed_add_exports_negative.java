//! options: --add-modules api --add-exports api/api=ALL-UNNAMED
//! tests: J04010 package-exported-by-add-exports
//! expect: none
//! verdict: javac 27.0.1.1 accept h=09c2734d5539d93a
// ===== file: modulepath/api/module-info.java =====
module api {
}
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {
}
// ===== file: Use.java =====
public class Use {
    api.Api api;
}

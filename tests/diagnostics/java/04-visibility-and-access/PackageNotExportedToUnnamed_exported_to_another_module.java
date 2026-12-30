//! options: --add-modules api
//! verdict: javac 27.0.1.1 reject h=9ac8cfa7b774280f compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@17:8
// ===== file: modulepath/other/module-info.java =====
module other {
    requires api;
}
// ===== file: modulepath/api/module-info.java =====
module api {
    exports api to other;
}
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {
}
// ===== file: Use.java =====
import api.Api;
//~^ J04010 package-exported-to-another-module

public class Use {
    Api api;
}

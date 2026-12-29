//! options: --add-modules api
//! verdict: javac 27.0.1.1 reject h=f17718d7f81885f9 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.from.unnamed,-)@13:5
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
    //~^ J04010 package-not-exported
}

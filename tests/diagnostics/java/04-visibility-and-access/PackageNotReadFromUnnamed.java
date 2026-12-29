//! verdict: javac 27.0.1.1 reject h=e48db34002acabf2 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@13:5
// ===== file: modulepath/api/module-info.java =====
module api {
    exports api;
}
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {
}
// ===== file: Use.java =====
public class Use {
    api.Api api;
    //~^ J04009 module-path-module-not-added
}

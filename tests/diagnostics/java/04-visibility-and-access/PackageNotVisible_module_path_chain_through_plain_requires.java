//! tests: J04003 owner-on-module-path-past-a-plain-requires
//! verdict: javac 27.0.1.1 reject h=107afaefec5ba648 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@28:8
// ===== file: modulepath/api/module-info.java =====
module api {
    exports api;
}
// ===== file: modulepath/api/api/Api.java =====
package api;

public class Api {}
// ===== file: modulepath/mid/module-info.java =====
// mid reads api, but its plain `requires` doesn't make its readers read api.
module mid {
    requires api;
    exports mid;
}
// ===== file: modulepath/mid/mid/Mid.java =====
package mid;

public class Mid {}
// ===== file: app/module-info.java =====
module app {
    requires mid;
}
// ===== file: app/app/Use.java =====
package app;

import api.Api;
//~^ J04003 owner-on-module-path-past-a-plain-requires
import mid.Mid;

class Use {
    Api a;
    Mid m;
}

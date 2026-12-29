//! tests: J25012 project-and-jar-module-import
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3e116d34018646b1
// ===== file: core/module-info.java =====
module core {
    exports core.api;
    exports core.friend to app;
}
// ===== file: core/core/api/CoreApi.java =====
package core.api;

public class CoreApi {}
// ===== file: core/core/friend/FriendApi.java =====
package core.friend;

public class FriendApi {}
// ===== file: mid/module-info.java =====
module mid {
    requires transitive core;
    exports mid.api;
}
// ===== file: mid/mid/api/MidApi.java =====
package mid.api;

public class MidApi {}
// ===== file: modulepath/ext/module-info.java =====
module ext {
    exports ext.api;
}
// ===== file: modulepath/ext/ext/api/ExtApi.java =====
package ext.api;

public class ExtApi {}
// ===== file: modulepath/tools/tools/alpha/Alpha.java =====
package tools.alpha;

public class Alpha {}
// ===== file: modulepath/tools/tools/beta/Beta.java =====
package tools.beta;

public class Beta {}
// ===== file: app/module-info.java =====
module app {
    requires mid;
    requires ext;
    requires tools;
}
// ===== file: app/app/Use.java =====
package app;

import module mid;
import module ext;
import module tools;

class Use {
    MidApi m;
    CoreApi c;
    FriendApi f;
    ExtApi e;
    Alpha a;
    Beta b;
}

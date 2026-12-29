//! test-modules: :a-test
//! verdict: javac 27.0.1.1 reject h=f80c4eee3f38764f compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.not.exported,-)@49:34
// ===== file: a/module-info.java =====
// MODULE: :a ->
module a {
    exports a.api;
}
// ===== file: a/a/internal/Hidden.java =====
// MODULE: :a ->
package a.internal;

public class Hidden {
    public int size() {
        return 0;
    }
}
// ===== file: a/a/api/Api.java =====
// MODULE: :a ->
package a.api;

public class Api {
    public a.internal.Hidden hidden() {
        return null;
    }
}
// ===== file: test/a/module-info.java =====
// MODULE: :a-test -> :a
open module a {
    exports a.internal;
}
// ===== file: test/a/a/api/ApiTest.java =====
// MODULE: :a-test -> :a
package a.api;

class ApiTest {}
// ===== file: b/module-info.java =====
// MODULE: :b -> :a
module b {
    requires a;
}
// ===== file: b/b/Use.java =====
// MODULE: :b -> :a
package b;

import a.api.Api;

class Use {
    int size() {
        return new Api().hidden().size();
        //~^ J04002 package-exported-only-by-a-test-descriptor
    }
}

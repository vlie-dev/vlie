//! test-modules: :a-test
//! verdict: javac 27.0.1.1 reject h=7ca7c3f55858dfc8 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@41:5
// ===== file: a/module-info.java =====
// MODULE: :a ->
module a {
    exports a.api;
}
// ===== file: a/a/api/Api.java =====
// MODULE: :a ->
package a.api;

public class Api {}
// ===== file: a/a/internal/Hidden.java =====
// MODULE: :a ->
package a.internal;

public class Hidden {}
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

import module a;

class Use {
    Api api;
    Hidden hidden;
    //~^ J06007 module-import-of-package-only-a-test-descriptor-exports
}

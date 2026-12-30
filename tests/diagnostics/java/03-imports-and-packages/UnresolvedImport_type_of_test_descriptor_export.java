//! test-modules: :a-test
//! verdict: javac 27.0.1.1 reject h=c7ea45d9b2bc8b7d compiler.err.doesnt.exist@32:17
// ===== file: a/module-info.java =====
// MODULE: :a ->
module a {
    exports a.api;
}
// ===== file: a/a/api/Api.java =====
// MODULE: :a ->
package a.api;

public class Api {}
// ===== file: test/a/module-info.java =====
// MODULE: :a-test -> :a
open module a {
    exports a.testkit;
}
// ===== file: test/a/a/testkit/Helper.java =====
// MODULE: :a-test -> :a
package a.testkit;

public class Helper {}
// ===== file: b/module-info.java =====
// MODULE: :b -> :a
module b {
    requires a;
}
// ===== file: b/b/Use.java =====
// MODULE: :b -> :a
package b;

import a.testkit.Helper;
//~^ J03001 type-only-a-test-compilation-exports

class Use {}

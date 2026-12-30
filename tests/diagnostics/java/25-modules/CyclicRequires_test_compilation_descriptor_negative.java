//! tests: J25002 test-compilation-descriptor-requires-a-dependent
//! expect: none
//! test-modules: :a-test
//! verdict: javac 27.0.1.1 reject h=22c13dc37f3b2a1c compiler.err.cyclic.requires@18:14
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
// MODULE: :a-test -> :a, :b
open module a {
    requires b;
    exports a.testkit;
}
// ===== file: test/a/a/testkit/Helper.java =====
// MODULE: :a-test -> :a, :b
package a.testkit;

public class Helper {}
// ===== file: b/b/Use.java =====
// MODULE: :b -> :a
package b;

public class Use {}
// ===== file: b/module-info.java =====
// MODULE: :b -> :a
module b {
    requires a;
    exports b;
}

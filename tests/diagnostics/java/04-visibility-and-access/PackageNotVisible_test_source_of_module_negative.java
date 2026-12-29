//! tests: J04003 owner-module-required-by-own-test-descriptor
//! tests: J04002 main-package-from-a-test-source-of-the-module
//! expect: none
//! test-modules: :a-test
//! verdict: javac 27.0.1.1 accept h=3536107894fd5507
// ===== file: a/module-info.java =====
// MODULE: :a ->
module a {
    exports a.api;
}
// ===== file: a/a/internal/Hidden.java =====
// MODULE: :a ->
package a.internal;

public class Hidden {}
// ===== file: a/a/api/Api.java =====
// MODULE: :a ->
package a.api;

public class Api {}
// ===== file: tool/module-info.java =====
// MODULE: :tool ->
module tool {
    exports tool;
}
// ===== file: tool/tool/Tool.java =====
// MODULE: :tool ->
package tool;

public class Tool {}
// ===== file: test/a/module-info.java =====
// MODULE: :a-test -> :a, :tool
open module a {
    requires tool;
}
// ===== file: test/a/a/api/ApiTest.java =====
// MODULE: :a-test -> :a, :tool
package a.api;

import a.internal.Hidden;
import tool.Tool;

class ApiTest {
    Api api;
    Hidden hidden;
    Tool tool;
    a.internal.Hidden qualified;
}

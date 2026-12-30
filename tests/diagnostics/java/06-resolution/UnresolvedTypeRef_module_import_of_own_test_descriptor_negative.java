//! tests: J06007 module-import-of-own-test-descriptor-export
//! expect: none
//! test-modules: :a-test
//! verdict: javac 27.0.1.1 accept h=00b9f699de3c1232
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
// ===== file: test/a/a/test/ApiTest.java =====
// MODULE: :a-test -> :a
package a.test;

import module a;

class ApiTest {
    Hidden hidden;
}

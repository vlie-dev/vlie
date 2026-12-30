//! tests: J25021 class-path-type-outside-the-exported-api
//! expect: none
//! xlint: exports
//! options: --add-reads m=ALL-UNNAMED
//! verdict: javac 27.0.1.1 accept h=d62978aea7a1e454
// ===== file: classpath/api/api/Api.java =====
package api;

public class Api {}
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/api/A.java =====
package m.api;

public class A {
    api.Api hidden() { return null; }

    public void body() {
        api.Api local = null;
    }
}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {
    public api.Api get() { return null; }
}

//! language-version: 2.3
//! kotlin-compiler: 2.3.0
//! tests: K46001 vertx-platform-type
//! verdict: kotlinc 2.3.0 accept h=67d517f226d77d54
// ===== file: io/vertx/codegen/annotations/Nullable.java =====
package io.vertx.codegen.annotations;

public @interface Nullable {}

// ===== file: a/Api.java =====
package a;

public class Api {
    @io.vertx.codegen.annotations.Nullable
    public String vertx() { return null; }
}

// ===== file: usage.kt =====
import a.Api

fun receiver(api: Api) {
    api.vertx().length //~ K46001 vertx-platform-type
}

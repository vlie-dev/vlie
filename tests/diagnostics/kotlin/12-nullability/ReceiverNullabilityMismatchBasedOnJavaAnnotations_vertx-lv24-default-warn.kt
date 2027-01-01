//! language-version: 2.4
//! tests: K12014 vertx-lv24-default-warn
//! verdict: kotlinc 2.5.0 accept h=f67828db81bd32c4 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@21:5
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
    api.vertx().length //~ K12014 vertx-lv24-default-warn
}

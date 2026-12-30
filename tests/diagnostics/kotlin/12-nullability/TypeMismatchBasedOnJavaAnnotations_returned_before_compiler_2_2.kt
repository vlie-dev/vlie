//! language-version: 2.1
//! kotlin-compiler: 2.1.21
//! options: -Xnullability-annotations=@org.jetbrains.annotations:warn
//! tests: K12013 returned-value
//! verdict: kotlinc 2.1.21 accept h=708274dd9dfbbf68 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@44:40 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@46:25

// ===== file: org/jetbrains/annotations/Nullable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: a/Api.java =====
package a;

import org.jetbrains.annotations.Nullable;

public class Api {
    @Nullable
    public String maybe() { return null; }
}

// ===== file: usage.kt =====
import a.Api

fun produce(block: () -> String) = block()

fun statement(api: Api): String {
    return api.maybe()
}

val Api.property: String
    get() {
        return maybe()
    }

fun lambda(api: Api) = produce { api.maybe() }
fun labeled(api: Api) = produce { return@produce api.maybe() }
fun anonymous(api: Api) = produce(fun(): String { return api.maybe() })

fun expressionBody(api: Api): String = api.maybe() //~ K12013 returned-value
fun initializer(api: Api) {
    val value: String = api.maybe() //~ K12013 returned-value
}

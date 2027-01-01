//! tests: K12004 java-annotation-family
//! tests: K12001 java-annotation-family
//! verdict: kotlinc 2.5.0 reject h=a612ca26a2db2bf1 ARGUMENT_TYPE_MISMATCH@54:17 ARGUMENT_TYPE_MISMATCH@55:18 UNSAFE_CALL@60:12 UNSAFE_CALL@62:13 UNSAFE_CALL@64:13 UNSAFE_CALL@66:10
// ===== file: com/android/annotations/NonNull.java =====
package com.android.annotations;

public @interface NonNull {}

// ===== file: com/android/annotations/Nullable.java =====
package com.android.annotations;

public @interface Nullable {}

// ===== file: io/reactivex/annotations/NonNull.java =====
package io.reactivex.annotations;

public @interface NonNull {}

// ===== file: io/reactivex/annotations/Nullable.java =====
package io.reactivex.annotations;

public @interface Nullable {}

// ===== file: edu/umd/cs/findbugs/annotations/PossiblyNull.java =====
package edu.umd.cs.findbugs.annotations;

public @interface PossiblyNull {}

// ===== file: io/vertx/codegen/annotations/Nullable.java =====
package io.vertx.codegen.annotations;

public @interface Nullable {}

// ===== file: a/Api.java =====
package a;

public class Api {
    public void android(@com.android.annotations.NonNull String s) {}
    public void reactive(@io.reactivex.annotations.NonNull String s) {}
    @com.android.annotations.Nullable
    public String android() { return null; }
    @io.reactivex.annotations.Nullable
    public String reactive() { return null; }
    @edu.umd.cs.findbugs.annotations.PossiblyNull
    public String findBugs() { return null; }
    @io.vertx.codegen.annotations.Nullable
    public String vertx() { return null; }
}

// ===== file: usage.kt =====
import a.Api

fun arguments(api: Api, s: String?) {
    api.android(s) //~ K12001 java-annotation-family
    api.reactive(s) //~ K12001 java-annotation-family
}

fun receivers(api: Api) {
    val android = api.android()
    android.length //~ K12004 java-annotation-family
    val reactive = api.reactive()
    reactive.length //~ K12004 java-annotation-family
    val findBugs = api.findBugs()
    findBugs.length //~ K12004 java-annotation-family
    val vertx = api.vertx()
    vertx.length //~ K12004 java-annotation-family
}

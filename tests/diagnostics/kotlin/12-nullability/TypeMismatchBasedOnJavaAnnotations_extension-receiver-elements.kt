//! options: -Xjspecify-annotations=warn
//! tests: K12013 extension-receiver-elements-near-miss
//! tests: K12014 extension-explicit-receiver-near-miss
//! varies: a nested annotation constrains elements independently of the platform receiver
//! verdict: kotlinc 2.5.0 accept h=0ce5505b54a8e211 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@46:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@48:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@49:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@50:5 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@51:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@53:5 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@54:5 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@55:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@57:5
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
public @interface Nullable {}

// ===== file: a/Box.java =====
package a;

public class Box<T> {}

// ===== file: a/Api.java =====
package a;
import org.jspecify.annotations.Nullable;

public class Api {
    public Box<@Nullable String> elements() { return null; }
    public @Nullable Box<@Nullable String> maybeElements() { return null; }
    public @Nullable String maybeString() { return null; }
}

// ===== file: usage.kt =====
import a.Api
import a.Box

fun Box<String>.text() {}
fun Box<String>?.nullableText() {}
val Box<String>.strictProp: Int get() = 0
val Box<String>?.nullableProp: Int get() = 0
val Box<String?>?.acceptedProp: Int get() = 0
fun Box<String?>?.nullableElements() {}
fun <T> Box<T>.asText() {}
fun <T> T.generic() {}

fun use(api: Api, optional: Api?) {
    api.elements().text() //~ K12013 extension-receiver-elements
    //~^ K46001 call-receiver
    api.maybeElements().text() //~ K12014 extension-non-null-receiver-elements
    api.maybeElements().nullableText() //~ K12013 extension-nullable-receiver-elements
    optional?.elements().nullableText() //~ K12013 extension-nullable-receiver-elements
    api.elements().strictProp //~ K12013 extension-property-elements
    //~^ K46001 field-receiver
    api.maybeElements().nullableProp //~ K12013 extension-property-elements
    api.maybeElements()?.text() //~ K12013 extension-safe-receiver-elements
    api.elements().asText<String>() //~ K12013 extension-explicit-receiver-elements
    //~^ K46001 call-receiver
    api.maybeString().generic<String>() //~ K12014 extension-explicit-receiver
    api.elements().nullableElements()
    api.elements().asText<String?>() //~ K46001 call-receiver
    api.maybeElements().acceptedProp
    api.maybeString().generic<String?>()
}

//! tests: K11003 mixed-java-mapped-kotlin-type-mismatch
//! tests: K11006 mixed-java-inapplicable-kotlin-named-arg
//! tests: K11006 receiver-java-refused-unrelated-kotlin-extension
//! verdict: kotlinc 2.4.20 reject h=24a043060df1f029 NAMED_ARGUMENTS_NOT_ALLOWED@18:13 NONE_APPLICABLE@25:9 NONE_APPLICABLE@33:8 NAMED_PARAMETER_NOT_FOUND@33:15
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: p/Base.java =====
package p;
public class Base {
    public void foo(int a) {}
}
// ===== file: p/Use.kt =====
package p

class SubUnrelated : Base() {
    fun foo(b: String) {}
    fun call() {
        foo(a = 1) //~ K11006 mixed-java-inapplicable-kotlin-named-arg
    }
}

class SubMatchingName : Base() {
    fun foo(a: String) {}
    fun call() {
        foo(a = 1) //~ K11003 mixed-java-mapped-kotlin-type-mismatch
    }
}

fun StringBuilder.append(label: String): StringBuilder = this

fun receiverMixed(sb: StringBuilder) {
    sb.append(label = "ok")
    sb.append(x = 1) //~ K11006 receiver-java-refused-unrelated-kotlin-extension
}

//! verdict: kotlinc 2.4.20 reject h=4dbc817f5c938e93 NO_ELSE_IN_WHEN@22:14 NO_ELSE_IN_WHEN@26:14 NO_ELSE_IN_WHEN@37:14 INCOMPATIBLE_TYPES@38:9 NO_ELSE_IN_WHEN@40:14 INCOMPATIBLE_TYPES@41:9 NO_ELSE_IN_WHEN@46:12 NO_ELSE_IN_WHEN@57:38 NO_ELSE_IN_WHEN@62:38 NO_ELSE_IN_WHEN@67:38 NO_ELSE_IN_WHEN@81:13 NO_ELSE_IN_WHEN@88:13 NO_ELSE_IN_WHEN@96:13 NO_ELSE_IN_WHEN@104:31
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: JavaEnum.java =====
public enum JavaEnum {
    FIRST,
    SECOND;

    public static JavaEnum second = SECOND;
}
// ===== file: test.kt =====
enum class A { A1, A2 }
class B
const val TRUE = true
const val FALSE = false
const val S1 = "s1"
const val S2 = "s2"
fun get(f: Boolean) = if (f) A.A1 else ""

fun anySubject() {
    val flag: Any = get(false)
    val l1 = when (flag!!) { //~ K22006 sampled-shape
        A.A1 -> B()
        A.A2 -> B()
    }
    val l2 = when (flag) { //~ K22006 sampled-shape
        A.A1 -> B()
        A.A2 -> B()
    }
}

fun stringSubject() {
    val flag = ""
    val l1 = when (flag!!) {
        else -> B()
    }
    val l2 = when (flag) { //~ K22006 sampled-shape
        A.A1 -> B()
    }
    val l3 = when (flag!!) { //~ K22006 sampled-shape
        A.A1 -> B()
    }
}

fun complex(arg: Boolean): String {
    return when (arg) { //~ K22006 sampled-shape
        (2 == 2) -> "truth"
        (2 == 1) -> "falsehood"
    }
}

fun untrivial0(b: Boolean): String = when (b) {
    true -> "true"
    false -> "false"
}

fun untrivial1(b: Boolean): String = when (b) { //~ K22006 sampled-shape
    (1 == 1) -> "true"
    ("" != "") -> "false"
}

fun untrivial2(b: Boolean): String = when (b) { //~ K22006 sampled-shape
    TRUE -> "true"
    false -> "false"
}

fun untrivial3(b: Boolean): String = when (b) { //~ K22006 sampled-shape
    true -> "true"
    (S1 == S2) -> "false"
}

fun constBoth(b: Boolean) {
    val s = when (b) {
        TRUE -> 1
        true -> 2
        false -> 3
    }
}

fun constOne(b: Boolean) {
    val s = when (b) { //~ K22006 sampled-shape
        TRUE -> 1
        false -> 2
    }
}

fun constTwice(b: Boolean) {
    val s = when (b) { //~ K22006 sampled-shape
        TRUE -> 1
        TRUE -> 2
        false -> 3
    }
}

fun constThrice(b: Boolean) {
    val s = when (b) { //~ K22006 sampled-shape
        TRUE -> 1
        TRUE -> 2
        TRUE -> 3
        false -> 4
    }
}

fun javaStatic(e: JavaEnum) = when (e) { //~ K22006 sampled-shape
    JavaEnum.second -> 2
}

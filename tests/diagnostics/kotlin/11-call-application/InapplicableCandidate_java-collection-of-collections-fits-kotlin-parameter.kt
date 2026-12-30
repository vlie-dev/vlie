//! tests: K11003 java-collection-of-collections-fits-kotlin-parameter
//! verdict: kotlinc 2.4.20 reject h=387469e63074534b ARGUMENT_TYPE_MISMATCH@28:11
// ===== file: p/Data.java =====
package p;

import java.util.*;

public class Data {
    public static Map<String, List<Integer>> groups() { return null; }
    public static List<List<String>> rows() { return null; }
}
// ===== file: q/Use.kt =====
package q

import p.Data

fun mutable(m: MutableMap<String, MutableList<Int>>) {}
fun readOnly(m: MutableMap<String, List<Int>>) {}
fun rows(r: MutableList<MutableList<String>>) {}
fun texts(m: MutableMap<String, List<String>>) {}

// A Java `List` inside another type is both a `List` and a `MutableList`, as
// it is on its own.
fun use() {
    mutable(Data.groups())
    readOnly(Data.groups())
    rows(Data.rows())
    texts(Data.groups())
//  ^^^^^ K11003
    val kept: MutableMap<String, MutableList<Int>>? = Data.groups()
    println(kept)
}

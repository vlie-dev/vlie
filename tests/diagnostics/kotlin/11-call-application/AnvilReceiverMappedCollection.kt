//! verdict: kotlinc 2.4.21 reject h=c47883d11f71a950 NAMED_ARGUMENTS_NOT_ALLOWED@30:16
//! language-version: 2.0
//! api-version: 2.0
//! tests: K11006 native-java-method
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/NamedArrayList.java =====
package library;
public class NamedArrayList extends java.util.ArrayList<String> {
    @Override public void add(int where, String what) { super.add(where, what); }
    public void extra(String name) {}
}
// ===== file: Use.kt =====
import library.NamedArrayList
class Own : java.util.ArrayList<String>()
fun direct(list: java.util.ArrayList<String>) {
    list.add(index = 1, element = "a")
}
fun inherited(list: Own) {
    list.add(index = 1, element = "a")
}
fun override(list: NamedArrayList) {
    list.add(index = 1, element = "a")
}
fun mutable(list: MutableList<String>) {
    list.add(index = 1, element = "a")
}
fun invalid(list: NamedArrayList) {
    list.extra(name = "a") //~ K11006 native-java-method
}

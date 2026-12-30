//! tests: K06011 bounded-receiver-java-interop
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3866ea2172a12cc5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// Java flexible platform types, Java arrays, wildcard captures, and
// Java-bounded type parameters select their matching `intersect` extension.
// ===== file: p/JavaHolders.java =====
package p;

import java.util.Collection;
import java.util.Collections;
import java.util.List;

public final class JavaHolders {
    public static Collection<String> flexibleCollection() {
        return Collections.emptyList();
    }

    public static String[] stringArray() {
        return new String[0];
    }

    public static List<? extends Collection<String>> wildcardCollections() {
        return Collections.emptyList();
    }

    public static final class Box<E extends Collection<String>> {
        public E get() {
            return null;
        }
    }
}
// ===== file: p/Use.kt =====
package p

fun useJavaReceivers(box: JavaHolders.Box<List<String>>, ys: Set<String>) {
    val a: Set<String>? = JavaHolders.flexibleCollection()?.intersect(ys)
    val b: Set<String>? = JavaHolders.stringArray()?.intersect(ys)
    val c: Set<String>? = JavaHolders.wildcardCollections()?.get(0)?.intersect(ys)
    val d: Set<String>? = box.get()?.intersect(ys)
    println("$a$b$c$d")
}

fun <E : Collection<String>> useGenericBox(box: JavaHolders.Box<E>, ys: Set<String>): Set<String>? =
    box.get()?.intersect(ys)

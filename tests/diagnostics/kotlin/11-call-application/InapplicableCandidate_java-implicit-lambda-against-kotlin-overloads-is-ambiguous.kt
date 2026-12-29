//! verdict: kotlinc 2.4.20 accept h=3e0dfa9dbf99aa31
//! tests: K11003 java-implicit-lambda-against-kotlin-overloads-is-ambiguous
// ===== file: klib/KSeq.kt =====
package klib

import java.util.Comparator
import java.util.function.Function
import java.util.function.ToIntFunction

interface KSeq<T> {
    fun maxBy(comparator: Comparator<in T>): T

    fun <U : Comparable<U>> maxBy(key: Function<in T, out U>): T

    companion object {
        @JvmStatic fun of(vararg chars: Char): KSeq<Char>? = null

        @JvmStatic fun amb(function: Function<String, Int>) {}

        @JvmStatic fun amb(function: ToIntFunction<String>) {}
    }
}
// ===== file: Use.java =====
// Kotlin source overloads, seen through their Java projection, are compared as
// Java overloads are: the implicitly typed lambda leaves both `amb` methods
// applicable and neither more specific, and `maxBy`'s nested `comparingInt`
// call decides nothing before selection.
import java.util.Comparator;
import klib.KSeq;

class Use {
    void use() {
        Character max = KSeq.of('1', '2').maxBy(Comparator.comparingInt(i -> i));
        KSeq.amb(s -> 1);
//          ^ J11006 implicit-lambda-against-kotlin-source-overloads
        KSeq.amb((String s) -> 1);
    }
}

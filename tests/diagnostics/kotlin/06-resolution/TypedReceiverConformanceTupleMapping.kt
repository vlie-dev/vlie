//! verdict: kotlinc 2.5.0 accept h=b9b82f9f0d6d32a3
//! at: K46001@26:5 K46001@26:21 K46001@26:30
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Tuple.java =====
package library;
public class Tuple<A, B> {
    public Tuple(A first, B second) {}
    public A _1() { return null; }
    public B _2() { return null; }
}
// ===== file: library/Partition.java =====
package library;
public interface Partition<T> {
    interface Mapper<T, R> { java.util.Iterator<R> apply(java.util.Iterator<T> items); }
    <R> Partition<R> mapPartitions(Mapper<T, R> mapper, boolean keepsPartitioning);
}
// ===== file: Use.kt =====
import library.Partition
import library.Tuple
operator fun <A, B> Tuple<A, B>.component1(): A = _1()
operator fun <A, B> Tuple<A, B>.component2(): B = _2()
fun <A, B> Iterator<A>.map(transform: (A) -> B): Iterator<B> = asSequence().map(transform).iterator()
fun <K, V, U> Partition<Tuple<K, V>>.mapKeys(f: (K) -> U): Partition<Tuple<U, V>> =
    mapPartitions({ it.map { (key, value) -> Tuple(f(key), value) } }, true)

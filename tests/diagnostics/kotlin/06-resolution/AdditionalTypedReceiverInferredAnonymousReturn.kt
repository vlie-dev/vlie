//! verdict: kotlinc 2.5.0 accept h=eac16f7df73057d2
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Event.java =====
package library;
public class Event {
    public enum ID { StreamStart }
    public boolean is(ID id) { return true; }
    public String getStartMark() { return ""; }
}
// ===== file: Use.kt =====
package probe
import library.Event
interface TokenStream<T> {
    fun next(): T
    fun current(): T
    companion object {
        operator fun <T> invoke(iter: Iterator<T>) = object : TokenStream<T> {
            var current: T? = null
            override fun next(): T { current = iter.next(); return current() }
            override fun current(): T = current ?: throw NoSuchElementException()
        }
    }
}
fun probe(events: Iterator<Event>) {
    val stream = TokenStream(events)
    require(stream.next().`is`(Event.ID.StreamStart)) { "Expected stream start at ${stream.current().startMark}" }
}

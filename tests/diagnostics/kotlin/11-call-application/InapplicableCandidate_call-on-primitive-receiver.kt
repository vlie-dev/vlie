//! verdict: kotlinc 2.4.20 accept h=26ffc471e5b0df15
//! tests: K11003 call-on-primitive-receiver
//! expect: none
// ===== file: r/Counter.java =====
package r;

public class Counter {
    public int count() {
        return 1;
    }

    public boolean empty() {
        return false;
    }
}
// ===== file: k/Use.kt =====
package k

import r.Counter

fun widen(x: Int, d: Double): Double = x.toDouble() + d.coerceAtLeast(1.0) + x.plus(2)

fun text(flag: Boolean, c: Char): String = flag.toString() + c.uppercaseChar() + 3.compareTo(4)

fun counted(counter: Counter): Int = counter.count().plus(1) + counter.count().coerceAtMost(5)

fun shown(counter: Counter): String = counter.empty().toString()

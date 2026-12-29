//! verdict: kotlinc 2.4.20 accept h=b8cba0c8cb0575a4
//! tests: K11002 extension-over-member-of-another-arity
//! expect: none
// ===== file: r/Rule.java =====
package r;

public class Rule {
    public int count;

    public void apply(Object target, Object context) {
    }

    public int also(int count) {
        return count;
    }
}
// ===== file: k/Use.kt =====
package k

import r.Rule

fun configured(): Int = Rule().apply { count = 1 }.count

fun counted(): Int = Rule().also { it.count = 2 }.count

fun member(rule: Rule): Int {
    rule.apply(1, 2)
    return rule.also(3)
}

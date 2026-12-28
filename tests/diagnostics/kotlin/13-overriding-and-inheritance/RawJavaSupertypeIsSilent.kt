//! tests: K13003 raw-java-supertype
//! tests: K13005 raw-java-supertype
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c0b0afc008115d38
// ===== file: p/Mid.java =====
package p;

public abstract class Mid implements Comparable {}
// ===== file: Use.kt =====
class Ordered : p.Mid() {
    override fun compareTo(other: Any?): Int = 0
}

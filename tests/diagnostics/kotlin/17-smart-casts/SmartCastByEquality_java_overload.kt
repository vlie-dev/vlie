//! expect: none
//! verdict: kotlinc 2.5.0 accept h=01518385d7c8ef7e
// An overload of `equals` leaves the one of `Any` as it is.
fun java(value: Overloaded, x: Any) {
    if (value == x) { val same: Overloaded = x }
}
// ===== file: Overloaded.java =====
public final class Overloaded {
    public boolean equals(Overloaded other) {
        return true;
    }
}

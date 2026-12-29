//! tests: K06008 java-enum-entries-read-only-compound-assign
//! verdict: kotlinc 2.4.20 reject h=b5c81555ec41958d ASSIGN_OPERATOR_AMBIGUITY@20:10
// ===== file: Color.java =====
public enum Color {
    RED,
    BLUE;
}
// ===== file: Use.kt =====
import kotlin.enums.EnumEntries

operator fun EnumEntries<Color>.times(n: Int): EnumEntries<Color> = this
operator fun EnumEntries<Color>.timesAssign(n: Int) {}

fun compoundOnEntries() {
    Color.entries *= 2
}

fun compoundOnMutableCopy() {
    var copy: EnumEntries<Color> = Color.entries
    copy *= 2
    //   ^^ K06008
}

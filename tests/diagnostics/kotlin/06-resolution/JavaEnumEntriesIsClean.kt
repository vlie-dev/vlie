//! tests: K06004 java-enum-entries
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c7d198f5c097ca24
// ===== file: Color.java =====
public enum Color {
    RED,
    GREEN,
    BLUE;
}
// ===== file: Use.kt =====
import java.time.DayOfWeek

fun findDay(): DayOfWeek = DayOfWeek.entries.first { it.value == 1 }

fun findColor(): Color = Color.entries.first { it.name == "RED" }

//! verdict: kotlinc 2.4.20 reject h=d3534a1f4dc6338a NO_COMPANION_OBJECT@7:13
//! tests: K06009 no-companion-java-record
// ===== file: Point.java =====
public record Point(int x, int y) {}
// ===== file: use.kt =====
fun f() {
    val p = Point
         // ^^^^^ K06009
}

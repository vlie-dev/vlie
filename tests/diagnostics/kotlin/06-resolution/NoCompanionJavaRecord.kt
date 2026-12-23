// ===== file: Point.java =====
public record Point(int x, int y) {}
// ===== file: use.kt =====
fun f() {
    val p = Point
         // ^^^^^ K06009
}

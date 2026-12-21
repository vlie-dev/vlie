// ===== file: A.kt =====
fun a() = b()
// ===== file: B.kt =====
fun b() = a()
     // ^^^^^ K10001 mutual-recursion

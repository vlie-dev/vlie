// ===== file: A.kt =====
fun a() = b()
// ===== file: B.kt =====
fun b() = c()
// ===== file: C.kt =====
fun c() = a()
     // ^^^^^ K10001 indirect-recursion
// ===== after edit: A.kt =====
fun a(): Int = b()
// ===== after edit: A.kt =====
fun a() = b()

// ===== file: A.kt =====
fun a() = b()
// ===== file: B.kt =====
fun b() = a()
// ===== file: Caller.kt =====
fun d(): Int = a()
            // ^^^ K10001 call-into-cycle
// ===== after edit: A.kt =====
fun a(): Int = b()

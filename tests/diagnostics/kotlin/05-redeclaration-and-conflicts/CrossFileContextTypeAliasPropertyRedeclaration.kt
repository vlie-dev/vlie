//! verdict: kotlinc 2.4.20 reject h=5e8114cc71a08af5 REDECLARATION@7:21 REDECLARATION@11:23
// ===== file: First.kt =====
package p

class Ctx
typealias MyCtx = Ctx
context(c: Ctx) val held: Int get() = 1
// ===== file: Second.kt =====
package p

context(c: MyCtx) val held: Int get() = 2
                   // ^^^^ K05001 typealias-expanded-context

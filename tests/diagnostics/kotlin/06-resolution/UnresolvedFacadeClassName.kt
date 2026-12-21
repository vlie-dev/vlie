// ===== file: p/Box.kt =====
package p

fun helper(): Int = 1
// ===== file: q/Use.kt =====
package q

// A file's facade class is a name only Java sees.
import p.BoxKt
//~^ K03001
import p.BoxKt.helper
//~^ K03001

// The call through the unresolved name reports the name alone, as kotlinc
// does: a receiver of unknown type can't show that `helper` is missing.
fun use(): Int = BoxKt.helper()
              // ^^^^^ K06004

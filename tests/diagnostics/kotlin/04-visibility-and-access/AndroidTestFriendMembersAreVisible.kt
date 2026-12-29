//! verdict: kotlinc 2.4.20 accept h=a339308e8e96a78f
//! expect: none
// ===== file: Main.kt =====
// MODULE: main
package p
internal object Db { const val VERSION = 1 }
internal val String.ready: Boolean get() = isEmpty()
// ===== file: Unit.kt =====
// MODULE: test -> friend:main
package q
import p.Db
import p.ready
fun version() = Db.VERSION
fun ready() = "".ready
// ===== file: Instrumentation.kt =====
// MODULE: androidTest -> friend:main
package q
import p.Db
import p.ready
fun version() = Db.VERSION
fun ready() = "".ready

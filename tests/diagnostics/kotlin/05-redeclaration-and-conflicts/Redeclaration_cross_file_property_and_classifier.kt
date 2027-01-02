//! verdict: kotlinc 2.5.0 reject h=3bc3e7cd5f16ee1c REDECLARATION@7:13 REDECLARATION@12:13
//! tests: K05001 cross-file-property-and-classifier
// ===== file: First.kt =====
package p

class Shared
private val Hidden = 1
val Int.Extension get() = 1
// ===== file: Second.kt =====
package p

private val Shared = 1
         // ^^^^^^ K05001
class Hidden
class Extension

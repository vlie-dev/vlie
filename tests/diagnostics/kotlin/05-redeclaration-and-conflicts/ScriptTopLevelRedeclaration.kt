// No single-invocation kotlinc verdict: kotlinc compiles .kts scripts separately
// from .kt sources in the same package.
// ===== file: Other.kt =====
package p

class A
val x = 1
// ===== file: script.kts =====
package p

class A
   // ^ K05002 script-top-level-classifier
class A
   // ^ K05002 script-top-level-classifier

val x = 1
 // ^ K05001 script-top-level-property
val x = 2
 // ^ K05001 script-top-level-property

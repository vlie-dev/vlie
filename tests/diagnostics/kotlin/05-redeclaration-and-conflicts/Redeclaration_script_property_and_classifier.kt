//! verdict: kotlinc 2.5.0 reject h=688b6d94182309be REDECLARATION@8:9 REDECLARATION@10:11
//! tests: K05001 script-property-and-classifier
// ===== file: script.kts =====
val Top = 1
class Top

class Owner {
    val Nested = 1
     // ^^^^^^ K05001
    class Nested
       // ^^^^^^ K05001
}

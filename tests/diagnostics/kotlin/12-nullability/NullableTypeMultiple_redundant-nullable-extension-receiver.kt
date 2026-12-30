//! verdict: kotlinc 2.4.20 accept h=6832e50f954d6e63 REDUNDANT_NULLABLE@3:12 REDUNDANT_NULLABLE@5:12 REDUNDANT_NULLABLE@7:12
//! tests: K12012 redundant-nullable-extension-receiver
fun String??.ext() {}
//         ^ K12012
val String??.prop: Int get() = 1
//         ^ K12012
fun String???.ext3() {}
//         ^ K12012
//          ^ K12012

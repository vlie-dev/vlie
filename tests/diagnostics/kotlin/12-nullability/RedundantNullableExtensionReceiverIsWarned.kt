fun String??.ext() {}
//         ^ K12012
val String??.prop: Int get() = 1
//         ^ K12012
fun String???.ext3() {}
//         ^ K12012
//          ^ K12012

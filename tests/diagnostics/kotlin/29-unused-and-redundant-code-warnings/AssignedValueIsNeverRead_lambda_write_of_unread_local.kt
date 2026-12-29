//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=d7a6a4db9884a18b VARIABLE_NEVER_READ@4:9 ASSIGNED_VALUE_IS_NEVER_READ@6:14
fun writeOnly(): () -> Unit {
    var x = 0
//      ^ K29002 assigned-never-read
    return { x = 1 }
//           ^ K29003 lambda-write-of-unread-local
}

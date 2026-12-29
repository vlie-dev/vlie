//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=18772b01467cf3cb VARIABLE_NEVER_READ@4:9 ASSIGNED_VALUE_IS_NEVER_READ@6:5 VARIABLE_INITIALIZER_IS_REDUNDANT@11:17 ASSIGNED_VALUE_IS_NEVER_READ@14:5 VARIABLE_NEVER_READ@20:9 ASSIGNED_VALUE_IS_NEVER_READ@23:9 ASSIGNED_VALUE_IS_NEVER_READ@26:9
fun neverRead() {
    var counter = 0
     // ^ K29002 assigned-never-read
    counter = 1
 // ^ K29003 overwritten-or-unread
}

fun incrementedOnly(): Int {
    var steps = 0
             // ^ K29004 overwritten-before-read
    steps = 1
    steps++
 // ^ K29003 overwritten-or-unread
    return 0
}

fun declaredThenAssigned(flag: Boolean) {
    val label: String
     // ^ K29002 assigned-never-read
    if (flag) {
        label = "yes"
     // ^ K29003 overwritten-or-unread
    } else {
        label = "no"
     // ^ K29003 overwritten-or-unread
    }
}

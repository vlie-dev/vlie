//! enable: K29002, K29003, K29004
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

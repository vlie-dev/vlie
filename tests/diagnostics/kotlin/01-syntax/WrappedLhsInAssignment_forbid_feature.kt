//! options: -XXLanguage:+ForbidParenthesizedLhsInAssignments
fun f() {
    var x = 1
    (x) = 2
//  ^^^ K01066
    // noinspection K01066
    (x) = 3
//  ^^^ K01066
}

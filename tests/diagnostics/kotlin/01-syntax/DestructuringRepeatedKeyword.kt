//! language-version: 2.5
//! tests: K01035 repeated-keyword
//! verdict: kotlinc 2.5.0 reject h=a82fa5835290301e INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@13:5 UNRESOLVED_REFERENCE@13:6 SYNTAX@13:9 SYNTAX@13:10 SYNTAX@13:14 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@14:5 UNRESOLVED_REFERENCE@14:10 UNRESOLVED_REFERENCE@14:17 SYNTAX@14:20 SYNTAX@14:21 SYNTAX@14:25 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@15:5 SYNTAX@15:9 SYNTAX@15:10 SYNTAX@15:14 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@19:5 UNRESOLVED_REFERENCE@19:10 SYNTAX@19:18 SYNTAX@19:23 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@20:5 UNRESOLVED_REFERENCE@20:6 SYNTAX@20:10 SYNTAX@20:11 SYNTAX@20:16 ITERATOR_AMBIGUITY@24:5 SYNTAX@24:14 SYNTAX@24:15 SYNTAX@24:19 SYNTAX@24:24 SYNTAX@24:24 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@27:30 RETURN_TYPE_MISMATCH@27:31 UNRESOLVED_REFERENCE@27:31 SYNTAX@27:34 SYNTAX@27:35 SYNTAX@27:39 INITIALIZER_TYPE_MISMATCH@28:19
// An entry takes one keyword, and its name stands right after it.
@Target(AnnotationTarget.LOCAL_VARIABLE)
annotation class Mark

data class Two(val first: Int, val second: Int)

data class Three(val private: Int, val second: Int, val third: Int)

fun declarations(pair: Two) {
    (val var first, val second) = pair //~ K01035 two-keywords-in-declaration
    (val first, var var second) = pair //~ K01035 two-keywords-on-a-later-entry
    [val val first, val second] = pair //~ K01035 two-keywords-in-brackets
}

fun modifiersAfterTheKeyword(pair: Two, triple: Three) {
    (val private first, val second) = triple //~ K01035 modifier-after-keyword
    (val @Mark first, val second) = pair //~ K01035 annotation-after-keyword
}

fun loops(pairs: List<Two>) {
    for ((val var first, val second) in pairs) {} //~ K01035 two-keywords-in-loop
}

val lambda: (Two) -> Int = { (val val first, val second) -> 1 } //~ K01035 two-keywords-in-lambda
val after: String = 1 //~ K08001

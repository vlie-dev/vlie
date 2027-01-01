//! language-version: 2.5
//! tests: K01035 keyword-then-code-after
//! verdict: kotlinc 2.5.0 reject h=a730a450ede58489 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@11:5 SYNTAX@11:10 REDECLARATION@11:14 VARIABLE_WITH_NO_TYPE_NO_INITIALIZER@11:14 SYNTAX@11:19 REDECLARATION@12:10 SYNTAX@12:17 UNRESOLVED_REFERENCE@12:17 SYNTAX@12:23 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@13:5 REDECLARATION@13:10 UNRESOLVED_REFERENCE@13:10 SYNTAX@13:17 UNRESOLVED_REFERENCE@13:18 SYNTAX@13:23 SYNTAX@13:27 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@14:5 REDECLARATION@14:10 UNRESOLVED_REFERENCE@14:10 SYNTAX@14:17 UNRESOLVED_REFERENCE@14:17 SYNTAX@14:24 SYNTAX@14:25 SYNTAX@14:29 EXPRESSION_EXPECTED@15:6 VARIABLE_WITH_NO_TYPE_NO_INITIALIZER@15:16 SYNTAX@15:21 SYNTAX@15:21 ITERATOR_AMBIGUITY@19:5 SYNTAX@19:11 SYNTAX@19:11 SYNTAX@19:15 SYNTAX@19:20 SYNTAX@19:20 EXPRESSION_EXPECTED@20:5 ITERATOR_AMBIGUITY@20:5 SYNTAX@20:22 SYNTAX@20:22 SYNTAX@20:26 SYNTAX@20:34 TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR@20:34 SYNTAX@20:42 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@23:30 UNRESOLVED_REFERENCE@23:35 RETURN_TYPE_MISMATCH@23:42 UNRESOLVED_REFERENCE@23:46 SYNTAX@23:54 UNRESOLVED_REFERENCE@24:30 SYNTAX@24:35 SYNTAX@24:35
// The keyword stands before the pattern or first on each entry, never both.
@Target(AnnotationTarget.LOCAL_VARIABLE)
annotation class Mark

data class Two(val first: Int, val second: Int)

fun declarations(pair: Two) {
    val (val first, second) = pair //~ K01035 keyword-after-keyword
    (val first, second) = pair //~ K01035 entry-without-keyword
    (val first, @Mark val second) = pair //~ K01035 annotation-before-keyword
    (val first, private val second) = pair //~ K01035 modifier-before-keyword
    (@Mark val first, val second) = pair //~ K01035 annotation-before-first-keyword
}

fun loops(pairs: List<Two>) {
    for ((var first, second) in pairs) {} //~ K01035 var-in-loop
    for ((val first, var second) in pairs) {} //~ K01035 var-after-val-in-loop
}

val lambda: (Two) -> Int = { (val first, var second) -> 1 } //~ K01035 var-in-lambda
val mixed: (Two) -> Int = { (first, val second) -> 1 } //~ K01035 val-after-name-in-lambda
fun after() {}

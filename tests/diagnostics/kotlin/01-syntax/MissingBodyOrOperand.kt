//! tests: K01025 code-after-the-fault
//! tests: K01026 code-after-the-fault
//! tests: K01039 code-after-the-fault
//! tests: K01045 code-after-the-fault
//! tests: K01046 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=6b540cc41626e8a5 SYNTAX@8:41 SYNTAX@9:42 SYNTAX@11:7 SYNTAX@12:45 SYNTAX@14:34 SYNTAX@15:52 SYNTAX@16:17 SYNTAX@17:43
// Each place that needs a body or an operand reports a missing one.
fun whenBranch(x: Int) { when (x) { 1 -> } } //~ K01025 when-branch
fun whenElse(x: Int) { when (x) { else -> } } //~ K01025 when-else
fun whenBeforeNext(x: Int) { when (x) { 1 ->
    2 -> println(x) } } //~ K01025 when-branch-before-next
fun whenGuard(x: Any) { when (x) { is Int if -> println(1) //~ K01046 when-guard
    else -> println(2) } }
fun afterIf(x: Boolean) { if (x) } //~ K01039 after-if
fun afterElse(x: Boolean) { if (x) println(1) else } //~ K01039 after-else
fun label() { l@ } //~ K01045 label
fun whenCondition(x: Int) { when (x) { 1, } } //~ K01026 condition-after-comma
fun after() {}

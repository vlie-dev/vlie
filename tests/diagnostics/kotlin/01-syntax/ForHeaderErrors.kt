//! tests: K01034 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=8e04ca6a9a0f39bf ITERATOR_AMBIGUITY@4:34 SYNTAX@4:40 ITERATOR_AMBIGUITY@5:21 SYNTAX@5:26 ITERATOR_AMBIGUITY@6:23 SYNTAX@6:26 ITERATOR_AMBIGUITY@7:47 SYNTAX@7:47 ITERATOR_AMBIGUITY@8:34 SYNTAX@8:41 SYNTAX@8:43 SYNTAX@8:48 ITERATOR_AMBIGUITY@9:33 SYNTAX@9:39 SYNTAX@9:40
// A `for` header that misses a token keeps its body and the code after it.
fun missingIn(list: List<Int>) { for (x) { println(1) } } //~ K01034 missing-in
fun emptyHeader() { for () { } } //~ K01034 empty-header
fun missingParens() { for { } } //~ K01007 missing-parens
fun missingRange(list: List<Int>) { for (i in ) { } } //~ K01034 missing-range
fun otherWord(list: List<Int>) { for (i of list) { } } //~ K01034 other-word
fun unclosed(list: List<Int>) { for (x } //~ K01034 unclosed-before-next
fun after() {}

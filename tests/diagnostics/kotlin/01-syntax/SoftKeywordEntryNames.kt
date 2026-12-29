//! at: K01024@7:52 K01024@7:53 K01024@7:54 K01024@8:54 K01024@8:55 K01024@8:56 K01024@9:30 K01020@9:34
//! verdict: kotlinc 2.4.20 reject h=2c2ebfc25e0b6f1d SYNTAX@7:47 SYNTAX@7:52 SYNTAX@7:53 SYNTAX@7:54 SYNTAX@8:43 SYNTAX@8:54 SYNTAX@8:55 SYNTAX@8:56 SYNTAX@9:22 FUNCTION_DECLARATION_WITH_NO_NAME@9:23 SYNTAX@9:29
// A modifier keyword names an enum entry only where a `,`, a `;` or the `}`
// follows it. Before arguments or a body it is a modifier.
enum class Named { open, inline, data; }
annotation class Mark
enum class WithArguments(val n: Int) { ONE(1), open(2) } //~ K01024 keyword-before-arguments
enum class Annotated(val n: Int) { ONE(1), @Mark open(2) } //~ K01024 annotated-keyword-before-arguments
enum class WithBody { inline { } } //~ K01024 keyword-before-body
fun after() {}

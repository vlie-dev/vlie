//! tests: K01024 keyword-before-arguments
//! tests: K01024 annotated-keyword-before-arguments
//! tests: K01024 keyword-before-body
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=0203063d7bb52b38
// A modifier keyword names an enum entry where a `,`, a `;`, the `}`,
// arguments or a body follow it.
enum class Named { open, inline, data; }
annotation class Mark
enum class WithArguments(val n: Int) { ONE(1), open(2) }
enum class Annotated(val n: Int) { ONE(1), @Mark open(2) }
enum class WithBody { inline { } }
fun after() {}

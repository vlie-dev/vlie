//! tests: K01073 code-after-the-fault
//! tests: K01073 semicolon-after-block-body
//! verdict: kotlinc 2.4.20 reject h=4ed92dc8c139e5a1 SYNTAX@6:35 SYNTAX@7:43
// The `;` after an expression body belongs to the function, so it separates
// the function from no statement.
fun sameLine() { fun local() = 1; local() } //~ K01073 after-expression-body
fun beforeDeclaration() { fun local() = 1; val x = local() } //~ K01073 declaration-after-expression-body
fun nextLine() { fun local() = 1;
    local()
}
fun atTheEnd() { fun local() = 1; }
fun blockBody() { fun local(): Int { return 1 }; local() }
class Members { fun first() = 1; fun second() = 2; val third = 3 }

//! tests: K01020 code-after-the-fault
//! tests: K02010 no-declaration
//! verdict: kotlinc 2.4.20 reject h=22534643f9fb6dd8 SYNTAX@7:22 SYNTAX@9:26
// A run of modifiers that leads to no declaration is one fault, at the token
// after it.
annotation class Mark
public @Mark private 5 //~ K01020 after-modifiers
class Members {
    public @Mark private 5 //~ K01024 after-modifiers
    val kept = 1
}
val after = 1
